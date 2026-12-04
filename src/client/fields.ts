import { field, type Value } from "../value/value.ts";

export function textField(v: Value | undefined, name: string): string {
  const found = v ? field(v, name) : undefined;
  return found?.t === "text" ? found.s : "";
}

export function num(v: Value | undefined): number {
  return v?.t === "int" ? Number(v.n) : 0;
}
