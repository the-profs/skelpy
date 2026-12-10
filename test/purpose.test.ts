import { describe, expect, test } from "bun:test";
import { join } from "path";
import { readFileSync } from "fs";
import { load, World } from "../src/runtime/world.ts";
import { attachLog, copyLog, keysPath, readLogBytes } from "../src/log/disk.ts";
import { fileKeys, keyOf, memoryKeys } from "../src/log/keys.ts";
import { field, listOf, vtext, type Value } from "../src/value/value.ts";
import { processingOf, processingText } from "../src/tools/processing.ts";
import { programMap } from "../src/tools/map.ts";
import { folders, mistakesOf, programOf } from "./helpers.ts";

const folder = folders("purpose");

// A desk: a ticket's note is kept for support, its phone for no stated purpose; `uses` is what each declaration says.
const desk = (uses: { open?: string; view?: string; pure?: string; message?: string; extra?: string } = {}) => `purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
  personal phone of owner: Text
}

view Mine(Ticket)${uses.view ?? " for support"} {
  allow anyone
  id
  note
}

message Escalate(Ticket)${uses.message ?? " for support"} {
  allow anyone
  id
  note
}

shared tickets: List[Ticket] = []

flow mine(tickets) as Mine limit 5 where owner == caller

pure short(t: Ticket) -> Text${uses.pure ?? " for support"} { t.note }

effect open(personal note of caller: Text, personal phone of caller: Text)${uses.open ?? " for support"} {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note, phone: phone }
}

effect amend(id: Id) for support {
  allow caller == operator
  tickets[id].note <- "answered"
}

${uses.extra ?? ""}`;

const reasons = (source: string) => mistakesOf(() => load(source)).map((one) => `${one.span.line}: ${one.reason}`);

describe("what a person's data is kept for", () => {
  test("every declaration that uses a field kept for a purpose says it, and a field kept for none is free", () => {
    expect(reasons(desk())).toEqual([]);
    expect(reasons(desk({ open: "" }))).toEqual(["31: effect open uses Ticket.note, which is kept for support, and says no purpose"]);
    expect(reasons(desk({ view: "" }))).toEqual(["10: view Mine uses Ticket.note, which is kept for support, and says no purpose"]);
    expect(reasons(desk({ message: "" }))).toEqual(["16: message Escalate uses Ticket.note, which is kept for support, and says no purpose"]);
    expect(reasons(desk({ pure: "" }))).toEqual(["26: pure short uses Ticket.note, which is kept for support, and says no purpose"]);
    // Another purpose is not this one.
    const billing = desk({ open: " for billing", extra: `purpose billing "Charging for an order"\n\nrecord Card {\n  id: Id\n  personal number of id: Text for billing\n}\n` });
    expect(reasons(billing)).toEqual(["31: effect open uses Ticket.note, which is kept for support, and is for billing"]);
  });

  test("the help says the declaration with its purpose, and a purpose must be one", () => {
    const [error] = mistakesOf(() => load(desk({ pure: "" })));
    expect(error!.help).toBe("pure short(...) -> Text for support, if that is what it is for");
    expect(reasons(desk({ view: " for nope" }))).toEqual(["10: nope is not a purpose", "10: view Mine uses Ticket.note, which is kept for support, and is for nope"]);
    expect(reasons(desk({ extra: `purpose marketing "Telling people about offers"\n` }))).toEqual(["39: nothing is kept for marketing"]);
    expect(reasons(desk().replace("  id: Id\n  owner: Id\n", "  id: Id for support\n  owner: Id\n"))).toEqual(["4: Ticket.id is no person's, and only a person's data is kept for a purpose"]);
  });

  test("a purpose of another module is named through it", () => {
    const files = {
      "app.sky": `import desk\n\npurpose sales "Selling"\n\nrecord Lead {\n  id: Id\n  personal name of id: Text for desk.support, sales\n}\n\nshared leads: List[Lead] = []\n\neffect add(personal name of caller: Text) for sales {\n  allow anyone\n  leads[caller] <- Lead { id: caller, name: name }\n}\n`,
      "desk.sky": `export purpose support "Answering"\n`,
    };
    expect(mistakesOf(() => programOf(files))).toEqual([]);
  });
});

describe("the record of processing", () => {
  test("says each purpose, its data, who receives it, what uses it, and what is kept for no stated purpose", () => {
    const prog = load(desk());
    const record = processingOf(prog);
    expect(record.purposes).toEqual([
      {
        purpose: "support",
        text: "Answering a person's questions about their order",
        data: [{ field: "Ticket.note", whose: "the person owner names", kept: "until forget", receivedBy: ["the effect message Escalate goes to", "the person owner names, through flow mine (rows where owner == caller)"] }],
        usedBy: ["effect open", "effect amend", "pure short", "view Mine", "message Escalate"],
        writes: [],
        sentTo: [],
      },
    ]);
    expect(record.unstated).toEqual([{ field: "Ticket.phone", whose: "the person owner names", kept: "until forget", receivedBy: [] }]);
    const text = processingText(record);
    expect(text).toContain("Purpose support: Answering a person's questions about their order\n  data:\n  - Ticket.note, of the person owner names, kept until forget");
    expect(text).toContain("Kept for no stated purpose\n  - Ticket.phone, of the person owner names, kept until forget\n    received by: no one: no window receives it");
    // The map says what each field is kept for, so a review sees a purpose that changed.
    expect(programMap(prog).guarantees).toContain("Ticket.note is personal data of owner, kept for support, which forget clears; it reaches the effect message Escalate goes to; the person owner names, through flow mine (rows where owner == caller), and no one else");
    expect(processingText(processingOf(load("shared n = 0\n")))).toContain("The program keeps no personal data.");
  });

});

describe("a person's value kept for a time", () => {
  const kept = `purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  turn: Int
  personal note of owner: Text keep 2.days for support
  personal phone of owner: Text
}

shared tickets: List[Ticket] = []

effect open(personal note of caller: Text, personal phone of caller: Text) for support {
  allow anyone
  tickets[caller] <- Ticket { id: caller, owner: caller, turn: 0, note: note, phone: phone }
}

effect bump(id: Id) {
  allow anyone
  if tickets[id] is some(t) {
    tickets[id].turn <- t.turn + 1
  }
}
`;
  const DAY = 86_400_000;
  const noteOf = (world: { read(name: string): Value | undefined }) => {
    const row = listOf(world.read("tickets"))[0]!;
    return field(row, "note")!;
  };

  test("is cleared when the day after it ends, in the state, in the log, and in a copy made before", () => {
    const dir = folder();
    const path = join(dir, "desk.sky.log");
    const world = new World(load(kept));
    attachLog(world, path);
    const anna = world.session("anna");
    world.call("open", "anna", [vtext("call me"), vtext("555")]);
    const note = noteOf(world);
    expect(note.t === "personal" && note.until).toBe(((world.time + 2n * BigInt(DAY) + BigInt(DAY) - 1n) / BigInt(DAY)) * BigInt(DAY));
    // A row written again keeps the day its value is cleared after.
    world.advance(DAY);
    world.call("bump", "anna", [anna]);
    expect(noteOf(world)).toEqual(note.t === "personal" ? { ...note } : note);
    world.flush?.();
    const before = join(dir, "before.log");
    copyLog(path, before);
    expect(world.nextDue()).not.toBeNull();
    world.advance(2 * DAY);
    expect(noteOf(world)).toEqual({ t: "forgotten" });
    // What is not kept for a time stays, and the clearing is an event of the clock.
    expect(field(listOf(world.read("tickets"))[0]!, "phone")).toMatchObject({ t: "personal", v: vtext("555") });
    expect(world.log.at(-1)!.name).toBe("keep");
    world.flush?.();
    world.closeLog?.();
    // The log read again, and the copy made before the day ended, hold it forgotten: its key is gone.
    for (const file of [path, before]) {
      const again = new World(load(kept));
      again.keys = fileKeys(keysPath(path));
      again.loadLog(readLogBytes(file));
      expect(noteOf(again)).toEqual({ t: "forgotten" });
      expect(field(listOf(again.read("tickets"))[0]!, "phone")).toMatchObject({ t: "personal", v: vtext("555") });
      again.keys.close();
    }
    // The value is in no file as it was written.
    for (const file of [path, before]) expect(readFileSync(file).includes(Buffer.from("call me"))).toBe(false);
  });

  test("goes with its person when they are forgotten", () => {
    const keys = memoryKeys();
    keys.make("ab");
    keys.make(keyOf("ab", 10n));
    keys.make(keyOf("cd", 10n));
    keys.drop(["ab"]);
    expect([keys.get("ab"), keys.get(keyOf("ab", 10n)), keys.get(keyOf("cd", 10n))].map((key) => key === undefined)).toEqual([true, true, false]);
    expect(keys.expire(9n)).toEqual([]);
    expect(keys.expire(10n)).toEqual([keyOf("cd", 10n)]);
  });

  test("is said in the record of processing and the map", () => {
    const prog = load(kept);
    expect(processingOf(prog).purposes[0]!.data[0]!.kept).toBe("2 days after it is written, or until forget");
    expect(programMap(prog).guarantees).toContain("Ticket.note is personal data of owner, kept for support for 2 days, which forget clears; it reaches no window and no other effect");
  });
});

describe("the name of a purpose", () => {
  test("is apart from the names of values, since it is read only after for", () => {
    const source = `purpose notes "Keeping a person's notes"
purpose support "Answering a person's questions"

record Note {
  id: Id
  owner: Id
  personal text of owner: Text for notes, support
}

shared notes: List[Note] = []

effect write(personal text of caller: Text, notes_id: Id) for notes {
  allow anyone
  notes[notes_id] <- Note { id: notes_id, owner: caller, text: text }
}

effect rename(support: Int) {
  allow anyone
}
`;
    expect(reasons(source)).toEqual([]);
    expect(reasons(`${source}\npurpose notes "Again"\n`)).toEqual(["21: notes is already declared as a purpose"]);
  });

  test("is imported by its name, and reached through its module", () => {
    const files = (use: string, field: string) => ({
      "sky.json": `{ "name": "app", "version": "0.1.0", "main": "app.sky" }`,
      "app.sky": `${use}\n\nrecord Ticket {\n  id: Id\n  owner: Id\n  personal note of owner: Text for ${field}\n}\n\nshared support = 0\n`,
      "desk.sky": `export purpose support "Answering"\n`,
    });
    expect(mistakesOf(() => programOf(files("import desk { support }", "support")))).toEqual([]);
    expect(mistakesOf(() => programOf(files("import desk", "desk.support")))).toEqual([]);
    expect(mistakesOf(() => programOf(files("import desk", "desk.nope"))).map((one) => one.reason)).toEqual(["desk exports no purpose nope"]);
  });
});
