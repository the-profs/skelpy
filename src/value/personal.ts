import type { Program } from "../check/program.ts";
import { equal, idKey, mapContainers, reveal, type Value } from "./value.ts";

export function sealValue(value: Value, prog: Program): Value {
  if (value.t === "list" || value.t === "some" || value.t === "personal") {
    return mapContainers(value, (child) => sealValue(child, prog)) ?? value;
  }
  if (value.t !== "rec" || !value.type) return value;
  const record = prog.records.get(value.type);
  if (!record) return value;
  const f = value.f.map(([key, fieldValue]) => {
    const decl = record.fields.find((field) => field.name === key);
    const revealed = fieldValue.t === "personal" ? fieldValue.v : fieldValue;
    if (fieldValue.t === "forgotten" || revealed.t === "forgotten") return [key, { t: "forgotten" }] as [string, Value];
    const inner = sealValue(reveal(fieldValue), prog);
    if (!decl?.personal) return [key, inner] as [string, Value];
    const subject = reveal(value.f.find((pair) => pair[0] === decl.personal)?.[1]) ?? { t: "none" as const };
    return [key, { t: "personal" as const, subject, v: inner }] as [string, Value];
  });
  return { ...value, f };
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

export function indexMarks(index: Map<string, Set<string>>, forgetDone: Set<string>, value: Value, domain: string) {
  const walk = (item: Value, dom: string) => {
    if (item.t === "personal") {
      const key = idKey(item.subject);
      const found = index.get(key) ?? new Set<string>();
      found.add(dom);
      index.set(key, found);
      forgetDone.delete(key);
      walk(item.v, dom);
      return;
    }
    // A list row extends the domain. list, record, some, and personal are the containers in mapContainers.
    if (item.t === "list") {
      for (const child of item.xs) {
        const id = child.t === "rec" ? child.f.find((pair) => pair[0] === "id")?.[1] : undefined;
        walk(child, id ? `${dom}:${idKey(reveal(id) ?? id)}` : dom);
      }
      return;
    }
    if (item.t === "rec") for (const [, child] of item.f) walk(child, dom);
    if (item.t === "some") walk(item.v, dom);
  };
  walk(value, domain);
}
