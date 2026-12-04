import { equal, field, show, vtext, type Value } from "./value.ts";

export function rowKey(row: Value): string {
  const id = field(row, "id");
  if (id && id.t !== "none") return show(id);
  return show(row);
}

export function isDelta(value: Value): boolean {
  return text(value, "k") === "delta";
}

export function rowDelta(prev: Value | undefined, next: Value): Value {
  const before = prev?.t === "list" ? prev.xs : [];
  const after = next.t === "list" ? next.xs : [];
  const previous = new Map(before.map((row) => [rowKey(row), row]));
  const current = new Map(after.map((row) => [rowKey(row), row]));
  const upsert: Value[] = [];
  const drop: Value[] = [];
  for (const [key, row] of current) {
    const old = previous.get(key);
    if (!old || !equal(old, row)) upsert.push(row);
  }
  for (const key of previous.keys()) if (!current.has(key)) drop.push(vtext(key));
  return {
    t: "rec",
    f: [
      ["drop", { t: "list", xs: drop }],
      ["k", vtext("delta")],
      ["upsert", { t: "list", xs: upsert }],
    ],
  };
}

export function applyDelta(current: Value | undefined, delta: Value): Value {
  const rows = current?.t === "list" ? [...current.xs] : [];
  const drop = new Set((field(delta, "drop")?.t === "list" ? field(delta, "drop")!.xs : []).flatMap((item) => (item.t === "text" ? [item.s] : [])));
  const upsert = field(delta, "upsert")?.t === "list" ? field(delta, "upsert")!.xs : [];
  const kept = rows.filter((row) => !drop.has(rowKey(row)));
  for (const row of upsert) {
    const key = rowKey(row);
    const index = kept.findIndex((item) => rowKey(item) === key);
    if (index >= 0) kept[index] = row;
    else kept.push(row);
  }
  return { t: "list", xs: kept };
}

function text(value: Value, name: string): string {
  const found = field(value, name);
  return found?.t === "text" ? found.s : "";
}
