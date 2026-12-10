import type { Program } from "../check/program.ts";
import { sharedEnds } from "../log/log.ts";
import { carryRows } from "./rows.ts";
import { anyValue, equal, idKey, mapChanged, mapContainers, reveal, type Value } from "./value.ts";

// A day, in ms: a value kept for a time is cleared at the end of a day, and sealed with its key for that day.
export const DAY = 86_400_000n;

// A value as the state keeps it: each personal field of a record marked with its subject, and, of a field the program
// keeps for a time, with the end of the day after which it is cleared, counted from `now`, when it is written. A value
// that keeps its mark keeps its day: a row written again does not keep what it held longer.
export function sealValue(value: Value, prog: Program, now?: bigint): Value {
  if (value.t === "list" || value.t === "some" || value.t === "personal") {
    return mapContainers(value, (child) => sealValue(child, prog, now)) ?? value;
  }
  if (value.t !== "rec" || !value.type) return value;
  const record = prog.records.get(value.type);
  if (!record) return value;
  const f = value.f.map(([key, fieldValue]) => {
    const decl = record.fields.find((field) => field.name === key);
    const revealed = fieldValue.t === "personal" ? fieldValue.v : fieldValue;
    if (fieldValue.t === "forgotten" || revealed.t === "forgotten") return [key, { t: "forgotten" }] as [string, Value];
    const inner = sealValue(reveal(fieldValue), prog, now);
    if (!decl?.personal) return [key, inner] as [string, Value];
    const subject = reveal(value.f.find((pair) => pair[0] === decl.personal)?.[1]) ?? { t: "none" as const };
    const kept = fieldValue.t === "personal" ? fieldValue.until : undefined;
    const until = decl.keep === undefined || now === undefined ? undefined : (kept ?? ((now + BigInt(decl.keep) + DAY - 1n) / DAY) * DAY);
    return [key, { t: "personal" as const, subject, v: inner, ...(until !== undefined ? { until } : {}) }] as [string, Value];
  });
  return { ...value, f };
}

// A value with each person's value whose day has ended by `now` forgotten, or the same value when it holds none.
export function clearEnded(value: Value, now: bigint): Value {
  if (value.t === "personal" && value.until !== undefined && value.until <= now) return { t: "forgotten" };
  return mapChanged(value, (child) => clearEnded(child, now));
}

export function redactValue(value: Value, id: Value): Value {
  if (value.t === "personal" && equal(value.subject, id)) return { t: "forgotten" };
  return mapContainers(value, (child) => redactValue(child, id)) ?? value;
}

export function personalSubjects(value: Value, out: Value[] = []): Value[] {
  if (value.t === "personal") {
    if (value.subject.t === "id" && !out.some((id) => equal(id, value.subject))) out.push(value.subject);
    personalSubjects(value.v, out);
    return out;
  }
  if (value.t === "list") for (const child of value.xs) personalSubjects(child, out);
  if (value.t === "rec") for (const [, child] of value.f) personalSubjects(child, out);
  if (value.t === "some") personalSubjects(value.v, out);
  return out;
}

// The domain of a mark: where it is, down to the row. It is written out only when a mark is found in it, since
// most rows hold none and a log that opens walks every row of every event.
type Domain = { text?: string; up?: Domain; id?: Value };

function domainText(dom: Domain): string {
  dom.text ??= `${domainText(dom.up!)}:${idKey(reveal(dom.id!) ?? dom.id!)}`;
  return dom.text;
}

function walkMarks(value: Value, domain: string, visit: (key: string, domain: string) => void) {
  const walk = (item: Value, dom: Domain) => {
    if (item.t === "personal") {
      visit(idKey(item.subject), domainText(dom));
      walk(item.v, dom);
      return;
    }
    // A list row extends the domain. list, record, some, and personal are the containers in mapContainers.
    if (item.t === "list") {
      for (const child of item.xs) {
        if (child.t !== "rec") {
          walk(child, dom);
          continue;
        }
        const id = child.f.find((pair) => pair[0] === "id")?.[1];
        walk(child, id ? { up: dom, id } : dom);
      }
      return;
    }
    if (item.t === "rec") for (const [, child] of item.f) walk(child, dom);
    if (item.t === "some") walk(item.v, dom);
  };
  walk(value, { text: domain });
}

export function indexMarks(index: Map<string, Set<string>>, forgetDone: Set<string>, value: Value, domain: string) {
  walkMarks(value, domain, (key, dom) => {
    const found = index.get(key) ?? new Set<string>();
    found.add(dom);
    index.set(key, found);
    forgetDone.delete(key);
  });
}

// The exact inverse of indexMarks: it visits the same marks under the same domains.
export function unindexMarks(index: Map<string, Set<string>>, value: Value, domain: string) {
  walkMarks(value, domain, (key, dom) => {
    const found = index.get(key);
    if (!found) return;
    found.delete(dom);
    if (!found.size) index.delete(key);
  });
}

// A value that came out of the last commit is already sealed, and sealing is idempotent, so
// only the rows of a collection that are new objects are sealed again.
export function sealAgainst(before: Value | undefined, value: Value, prog: Program, now?: bigint): Value {
  if (value.t !== "list" || before?.t !== "list") return sealValue(value, prog, now);
  const { head, tail } = sharedEnds(before.xs, value.xs);
  const xs = value.xs.slice();
  for (let i = head; i < xs.length - tail; i++) xs[i] = sealValue(xs[i]!, prog, now);
  // The list the effect made carries what it took from the list before it, and the list sealed from it takes that on. One that did not come from the list before takes from it.
  carryRows(value.xs, xs, head, xs.length - tail);
  carryRows(before.xs, xs, head, xs.length - tail);
  return { t: "list", xs };
}

// What a window receives of a value: a `personal` value whose subject is the window's caller stays as it is, and
// anyone else's is sealed, wherever it travels, in a row of a flow, a shared value, or a record inside one. One a view
// shows to the people a relation ties to its row reaches them too, and keeps of its readers the window's alone, so
// it reads the same when it is read for the window again, and no window learns who else reads it.
export function forViewer(value: Value, viewer: Value | undefined): Value {
  if (value.t === "personal") {
    const { readers, ...kept } = value;
    if (viewer && equal(value.subject, viewer)) return kept;
    return viewer && readers?.some((reader) => equal(reader, viewer)) ? { ...kept, readers: [viewer] } : { t: "sealed" };
  }
  return mapContainers(value, (child) => forViewer(child, viewer)) ?? value;
}

// Whether a value holds a mark of a person, so that what a window receives of it depends on who is looking.
export function holdsPersonal(value: Value): boolean {
  return anyValue(value, (item) => item.t === "personal" || item.t === "sealed");
}
