// A declaration that moved or was renamed says the name the log knows: `export shared orders: ... was shop.orders`.
// The log is not rewritten (rule 4). Each time it is read, what it holds under an old name is read under the new
// one, and what is written after uses the new name.
import type { SchemaHeader } from "../check/schema.ts";
import { mapContainers, rec, vtext, type Value } from "../value/value.ts";
import { CROSS, textOf, type Event } from "./log.ts";

export type Renames = ReadonlyMap<string, string>;

const NAME = /[A-Za-z_][A-Za-z0-9_.]*/g;

function renamed(renames: Renames, name: string): string {
  return renames.get(name) ?? name;
}

// A field as the header writes it, `personal owner: Customer` or `lines: List[shop.Line]`: the kind after the colon
// may name a renamed record, and the field's own name is not renamed.
function renameField(renames: Renames, text: string): string {
  const colon = text.indexOf(": ");
  if (colon < 0) return text;
  return text.slice(0, colon + 2) + text.slice(colon + 2).replace(NAME, (word) => renamed(renames, word));
}

// A value as the log holds it: a record of a renamed kind is read as the new one, whatever holds it.
export function renameValue(renames: Renames, value: Value): Value {
  if (value.t === "tag") return renames.has(value.name) ? { t: "tag", name: renames.get(value.name)! } : value;
  if (value.t === "rec") {
    const f = value.f.map(([key, item]) => [key, renameValue(renames, item)] as [string, Value]);
    return value.type ? { ...value, type: renamed(renames, value.type), f } : { ...value, f };
  }
  return mapContainers(value, (child) => renameValue(renames, child)) ?? value;
}

// An operation of an event's schedule names an effect, and a crossing's key starts with it.
function renameOp(renames: Renames, op: Value): Value {
  if (op.t !== "rec") return op;
  const kind = textOf(op, "op");
  const f = op.f.map(([key, item]): [string, Value] => {
    if (item.t !== "text") return [key, renameValue(renames, item)];
    if (key === "undo" || key === "then" || (key === "name" && !textOf(op, "db"))) return [key, vtext(renamed(renames, item.s))];
    // A write to a database names its connection, which may have been renamed. Its key is not: the database holds
    // it, and a write in flight is known there by the key it was sent with.
    if (key === "db") return [key, vtext(renamed(renames, item.s))];
    if (key === "name") return [key, vtext(`${renamed(renames, textOf(op, "db"))}.exec`)];
    if (key === "key" && (kind === "after" || kind === "then")) return [key, vtext(renameCrossKey(renames, item.s))];
    // A run of a job at a time of day is known by `effect at minute in zone`.
    if (key === "job" && kind === "every") {
      const at = item.s.indexOf(" at ");
      return [key, vtext(at < 0 ? item.s : `${renamed(renames, item.s.slice(0, at))}${item.s.slice(at)}`)];
    }
    return [key, item];
  });
  return { ...op, f };
}

// What a gate's message is known by: its call id `gate:<gate>:<key>`, and the key of a gate's call in an effect,
// `<gate>\0<key>`. A gate that was renamed keeps the messages it already took, so one sent again is not run again.
export function renameCallId(renames: Renames, call: string): string {
  if (!call.startsWith("gate:")) return call;
  const end = call.indexOf(":", 5);
  if (end < 0) return call;
  return `gate:${renamed(renames, call.slice(5, end))}${call.slice(end)}`;
}

// The key of a message, `<effect>|<key>`, starts with the effect it calls; a mark of a message sent again with other
// values is `~<hash>:<key>`. A write to a database is known by `<connection>.exec|<key>`, which the database holds,
// and is not renamed: no rename names `<connection>.exec`.
export function renameCrossKey(renames: Renames, key: string): string {
  if (key.startsWith("~")) {
    const colon = key.indexOf(":");
    return colon < 0 ? key : `${key.slice(0, colon + 1)}${renameCrossKey(renames, key.slice(colon + 1))}`;
  }
  const bar = key.indexOf("|");
  return bar < 0 ? key : `${renamed(renames, key.slice(0, bar))}${key.slice(bar)}`;
}

export function renameGateKey(renames: Renames, key: string): string {
  // The event that took a message carries its key, then its intention and its place in it.
  if (key.startsWith(CROSS)) {
    const body = key.slice(CROSS.length);
    const cut = body.indexOf("\0");
    return `${CROSS}${renameCrossKey(renames, cut < 0 ? body : body.slice(0, cut))}${cut < 0 ? "" : body.slice(cut)}`;
  }
  const cut = key.indexOf("\0");
  if (cut <= 0) return key;
  return `${renamed(renames, key.slice(0, cut))}${key.slice(cut)}`;
}

// The key of an answered call, `<caller>\0<call id>`.
export function renameAnswered(renames: Renames, key: string): string {
  const cut = key.indexOf("\0");
  return cut < 0 ? key : `${key.slice(0, cut + 1)}${renameCallId(renames, key.slice(cut + 1))}`;
}

export function renameEvent(renames: Renames, event: Event): Event {
  if (renames.size === 0) return event;
  const schema: Record<string, number> = {};
  for (const [name, version] of Object.entries(event.schema)) schema[renamed(renames, name)] = version;
  const writes = event.writes.t === "rec" ? rec(Object.fromEntries(event.writes.f.map(([name, value]) => [renamed(renames, name), renameValue(renames, value)]))) : event.writes;
  const reads = event.reads.t === "list"
    ? { t: "list" as const, xs: event.reads.xs.map((read) => (read.t === "rec" ? { ...read, f: read.f.map(([key, item]): [string, Value] => [key, key === "name" && item.t === "text" ? vtext(renamed(renames, item.s)) : item]) } : read)) }
    : event.reads;
  const schedule = event.schedule.t === "list" ? { t: "list" as const, xs: event.schedule.xs.map((op) => renameOp(renames, op)) } : event.schedule;
  return {
    ...event,
    name: renamed(renames, event.name),
    args: renameValue(renames, event.args),
    result: renameValue(renames, event.result),
    reads,
    writes,
    schema,
    schedule,
    declassify: renameValue(renames, event.declassify),
    gateKey: renameGateKey(renames, event.gateKey),
    call: renameCallId(renames, event.call),
  };
}

export function renameHeader(renames: Renames, header: SchemaHeader): SchemaHeader {
  if (renames.size === 0) return header;
  return {
    records: header.records.map((record) => ({
      ...record,
      name: renamed(renames, record.name),
      ...(record.fields ? { fields: record.fields.map((text) => renameField(renames, text)) } : {}),
    })),
  };
}
