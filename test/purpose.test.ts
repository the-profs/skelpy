import { describe, expect, test } from "bun:test";
import { load } from "../src/runtime/world.ts";
import { processingOf, processingText } from "../src/tools/processing.ts";
import { programMap } from "../src/tools/map.ts";
import { mistakesOf, programOf } from "./helpers.ts";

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

  test("keep is refused until clearing on time is built", () => {
    expect(reasons(desk().replace("Text for support\n", "Text keep 2.years for support\n"))).toEqual(["6: Ticket.note says keep, and clearing a person's value on time is not built yet"]);
  });
});
