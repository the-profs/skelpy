// `skelpy processing`: the record of processing that article 30 of the GDPR asks of whoever holds personal data,
// worked out from the program alone (docs/design/personal.md). For each purpose: what it is for, the personal fields
// kept for it and whose, who receives them, the declarations that use them, the databases they write to, the other
// systems they are sent to, and how long each is kept. The personal fields kept for no stated purpose are said apart, and where all of it is kept at the end.
import type { Program } from "../check/program.ts";
import type { Field, Item } from "../syntax/parser.ts";
import { showDuration } from "../syntax/show.ts";
import { programMap, readersOf, systemText } from "./map.ts";

export type Kept = { field: string; whose: string; kept: string; receivedBy: string[] };
// Another system a purpose sends a person's data to: a model, a service, or a database a query asks, by the effect
// that sends it.
// `keeps` is what the program says the system keeps of it: nothing, for a model or a service, and a database a query
// asks only reads.
export type Sent = { system: string; kind: "model" | "service" | "database"; address: string; by: string; keeps: string };
export type PurposeRecord = { purpose: string; text: string; data: Kept[]; usedBy: string[]; writes: string[]; sentTo: Sent[] };
export type Processing = { purposes: PurposeRecord[]; unstated: Kept[]; where: string; rights: string };

export function processingOf(prog: Program): Processing {
  const map = programMap(prog);
  const kept = (record: Item & { k: "record" }, field: Field): Kept => ({
    field: `${record.name}.${field.name}`,
    whose: `the person ${field.personal} names`,
    kept: field.keep !== undefined ? `${showDuration(field.keep)} after it is written, or until forget` : "until forget",
    receivedBy: readersOf(prog, record, field),
  });
  const personal = [...prog.records.values()].flatMap((record) => record.fields.filter((field) => field.personal).map((field) => ({ record, field })));
  const users = [...prog.effects.values(), ...prog.pures.values(), ...prog.views.values(), ...prog.messages.values()];
  const purposes = [...prog.purposes.values()].map((purpose) => {
    const using = users.filter((user) => user.purposes?.includes(purpose.name));
    return {
      purpose: purpose.name,
      text: purpose.text,
      data: personal.filter(({ field }) => field.purposes?.includes(purpose.name)).map(({ record, field }) => kept(record, field)),
      usedBy: using.map((user) => `${user.k} ${user.name}`),
      writes: using.flatMap((user) => map.effects.find((effect) => user.k === "effect" && effect.name === user.name)?.writes ?? []),
      sentTo: sentFor(prog, purpose.name),
    };
  });
  return {
    purposes,
    unstated: personal.filter(({ field }) => !field.purposes).map(({ record, field }) => kept(record, field)),
    where: "the program's log, on its server, each personal value sealed with a key of its person kept apart from the log, so a copy or a backup of the log cannot open it once the key is deleted",
    rights: "skelpy person <id> exports what is held about a person; skelpy forget <id>, or forget in the program, deletes their key and clears their values",
  };
}

// The record as a person reads it.
export function processingText(record: Processing): string {
  const out = ["Record of processing (GDPR article 30), from the program"];
  const data = (items: Kept[]) => items.flatMap((item) => [`  - ${item.field}, of ${item.whose}, kept ${item.kept}`, `    received by: ${item.receivedBy.length ? item.receivedBy.join("; ") : "no one: no window receives it"}`]);
  for (const purpose of record.purposes) {
    out.push("", `Purpose ${purpose.purpose}: ${purpose.text}`, "  data:", ...data(purpose.data));
    out.push(`  used by: ${purpose.usedBy.length ? purpose.usedBy.join(", ") : "nothing yet"}`);
    if (purpose.writes.length) out.push(`  written to databases: ${purpose.writes.join("; ")}`);
    for (const sent of purpose.sentTo) out.push(`  sent to ${sent.system}, a ${sent.kind} at ${sent.address}, by ${sent.by}, which ${sent.keeps}`);
  }
  if (record.unstated.length) out.push("", "Kept for no stated purpose", ...data(record.unstated));
  if (!record.purposes.length && !record.unstated.length) out.push("", "The program keeps no personal data.");
  out.push("", `Where it is kept: ${record.where}.`, `A person's rights: ${record.rights}.`);
  return out.join("\n");
}

// The other systems a purpose sends to, once each for an effect.
function sentFor(prog: Program, purpose: string): Sent[] {
  const seen = new Set<string>();
  return prog.sends.filter((send) => send.purpose === purpose).flatMap((send) => {
    const secret = prog.secrets.find((item) => item.name === send.system);
    if (!secret || seen.has(`${send.system}\0${send.effect}`)) return [];
    seen.add(`${send.system}\0${send.effect}`);
    const kind = secret.source === "model" ? "model" : secret.source === "http" ? "service" : "database";
    const address = secret.address ?? systemText(prog, secret.name).replace(/^.* at /, "");
    const keeps = kind === "database" ? "reads it and keeps nothing of it" : secret.forgetPath !== undefined ? `deletes a person's data when forget asks it, at ${secret.forgetPath}` : "keeps nothing of it, as the program says";
    return [{ system: send.system, kind, address, by: send.effect, keeps }];
  });
}
