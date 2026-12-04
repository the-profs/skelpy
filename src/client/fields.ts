import { field, type Value } from "../value/value.ts";

export function textField(v: Value | undefined, name: string): string {
  const found = v ? field(v, name) : undefined;
  return found?.t === "text" ? found.s : "";
}

export function num(v: Value | undefined): number {
  return v?.t === "int" ? Number(v.n) : 0;
}

export function rec(fields: Record<string, Value>): Value {
  return { t: "rec", f: Object.entries(fields).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)) };
}
