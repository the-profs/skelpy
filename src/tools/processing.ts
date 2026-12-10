// `skelpy processing`: the record of processing that article 30 of the GDPR asks of whoever holds personal data,
// worked out from the program alone (docs/design/personal.md). For each purpose: what it is for, the personal fields
// kept for it and whose, who receives them, the declarations that use them, the databases they write to, and how long
// each is kept. The personal fields kept for no stated purpose are said apart, and where all of it is kept at the end.
import type { Program } from "../check/program.ts";
import type { Field, Item } from "../syntax/parser.ts";
import { programMap, readersOf } from "./map.ts";

export type Kept = { field: string; whose: string; kept: string; receivedBy: string[] };
export type PurposeRecord = { purpose: string; text: string; data: Kept[]; usedBy: string[]; writes: string[] };
export type Processing = { purposes: PurposeRecord[]; unstated: Kept[]; where: string; rights: string };

export function processingOf(prog: Program): Processing {
  const map = programMap(prog);
  const kept = (record: Item & { k: "record" }, field: Field): Kept => ({
    field: `${record.name}.${field.name}`,
    whose: `the person ${field.personal} names`,
    kept: field.keep !== undefined ? `${days(field.keep)} after it is written, or until forget` : "until forget",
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
    };
  });
  return {
    purposes,
    unstated: personal.filter(({ field }) => !field.purposes).map(({ record, field }) => kept(record, field)),
    where: "the program's log, on its server, each personal value sealed with a key of its person kept apart from the log, so a copy or a backup of the log cannot open it once the key is deleted",
    rights: "skelpy person <id> exports what is held about a person; skelpy forget <id>, or forget in the program, deletes their key and clears their values",
  };
}

function days(ms: number): string {
  const day = 86_400_000;
  if (ms % (365 * day) === 0) return `${ms / (365 * day)} year${ms === 365 * day ? "" : "s"}`;
  if (ms % day === 0) return `${ms / day} day${ms === day ? "" : "s"}`;
  return `${ms} ms`;
}

// The record as a person reads it.
export function processingText(record: Processing): string {
  const out = ["Record of processing (GDPR article 30), from the program"];
  const data = (items: Kept[]) => items.flatMap((item) => [`  - ${item.field}, of ${item.whose}, kept ${item.kept}`, `    received by: ${item.receivedBy.length ? item.receivedBy.join("; ") : "no one: no window receives it"}`]);
  for (const purpose of record.purposes) {
    out.push("", `Purpose ${purpose.purpose}: ${purpose.text}`, "  data:", ...data(purpose.data));
    out.push(`  used by: ${purpose.usedBy.length ? purpose.usedBy.join(", ") : "nothing yet"}`);
    if (purpose.writes.length) out.push(`  written to databases: ${purpose.writes.join("; ")}`);
  }
  if (record.unstated.length) out.push("", "Kept for no stated purpose", ...data(record.unstated));
  if (!record.purposes.length && !record.unstated.length) out.push("", "The program keeps no personal data.");
  out.push("", `Where it is kept: ${record.where}.`, `A person's rights: ${record.rights}.`);
  return out.join("\n");
}
