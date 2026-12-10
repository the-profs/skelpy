// `skelpy person <id>`: everything the program holds about one person, as data they can read and take elsewhere
// (GDPR articles 15 and 20). Their own values, wherever they are; each row that names them, with what of it is not
// a person's; and each call they made, with what it was given. Another person's value in any of these is said to be
// there, and not what it is. Read from the log and its keys, so it is what the server would hold after a restart.
import type { Program } from "../check/program.ts";
import type { Event } from "../log/log.ts";
import { equal, idKey, listOf, show, type Value } from "../value/value.ts";

export type Held = { where: string; value: unknown };
export type Call = { seq: string; time: string; effect: string; args: Record<string, unknown> };
export type PersonExport = { person: string; forgotten: boolean; values: Held[]; rows: Held[]; calls: Call[] };

export function exportPerson(prog: Program, shared: Map<string, Value>, log: Event[], id: Value, forgotten: boolean): PersonExport {
  const values: Held[] = [];
  const rows: Held[] = [];
  for (const [name, value] of shared) {
    if (!prog.shared.has(name)) continue;
    if (value.t === "list" && value.xs.every((row) => row.t === "rec")) {
      for (const row of value.xs) {
        const key = row.t === "rec" ? row.f.find(([field]) => field === "id")?.[1] : undefined;
        const where = key ? `${name}[${idKey(key)}]` : name;
        if (holds(row, id)) values.push({ where, value: json(row, id) });
        else if (names(row, id)) rows.push({ where, value: json(row, id) });
      }
      continue;
    }
    if (holds(value, id)) values.push({ where: name, value: json(value, id) });
  }
  const calls = log
    .filter((event) => equal(event.caller, id))
    .map((event) => {
      // What each call was given, by the names of its parameters: a secret is not given by the caller.
      const params = (prog.effects.get(prog.renames.get(event.name) ?? event.name)?.params ?? []).filter((param) => !param.secret);
      const given = listOf(event.args).map((arg, i) => [params[i]?.name ?? String(i), json(arg, id)]);
      return { seq: String(event.seq), time: new Date(Number(event.time)).toISOString(), effect: event.name, args: Object.fromEntries(given) };
    });
  return { person: idKey(id), forgotten, values, rows, calls };
}

// Whether a value holds a value of this person's.
function holds(value: Value, id: Value): boolean {
  if (value.t === "personal") return equal(value.subject, id) || holds(value.v, id);
  if (value.t === "locked") return equal(value.subject, id);
  if (value.t === "rec") return value.f.some(([, inner]) => holds(inner, id));
  if (value.t === "list") return value.xs.some((inner) => holds(inner, id));
  if (value.t === "some") return holds(value.v, id);
  return false;
}

// Whether a value names this person by their Id, a row whose owner they are.
function names(value: Value, id: Value): boolean {
  if (value.t === "id") return equal(value, id);
  if (value.t === "rec") return value.f.some(([, inner]) => names(inner, id));
  if (value.t === "list") return value.xs.some((inner) => names(inner, id));
  if (value.t === "some" || value.t === "personal") return names(value.v, id);
  return false;
}

// A value as JSON: a person's own as it is, another person's said to be there and not what it is.
export function json(value: Value, id: Value): unknown {
  switch (value.t) {
    case "int":
      return Number.isSafeInteger(Number(value.n)) ? Number(value.n) : String(value.n);
    case "text":
      return value.s;
    case "bool":
      return value.v;
    case "money": {
      const [currency, amount] = show(value).split(" ");
      return { amount, currency };
    }
    case "id":
      return idKey(value);
    case "list":
      return value.xs.map((inner) => json(inner, id));
    case "rec":
      return Object.fromEntries(value.f.map(([key, inner]) => [key, json(inner, id)]));
    case "none":
      return null;
    case "some":
      return json(value.v, id);
    case "personal":
      return equal(value.subject, id) ? json(value.v, id) : "another person's value";
    case "locked":
    case "sealed":
      return equal("subject" in value ? value.subject : { t: "none" }, id) ? "sealed, and its key is gone" : "another person's value";
    case "forgotten":
      return "forgotten";
    case "tag":
      return value.name;
  }
}
