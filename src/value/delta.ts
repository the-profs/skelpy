import { equal, field, show, vtext, listOf, type Value } from "./value.ts";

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
  // The rows a window keeps stay where they were and a new one goes last; when the list holds them in another order,
  // as a row put among the others, the delta says the order too.
  const keys = [...current.keys()];
  const kept = [...previous.keys()].filter((key) => current.has(key));
  const added = keys.filter((key) => !previous.has(key));
  const moved = [...kept, ...added].some((key, at) => key !== keys[at]);
  return {
    t: "rec",
    f: [
      ["drop", { t: "list", xs: drop }],
      ["k", vtext("delta")],
      ...(moved ? [["order", { t: "list", xs: keys.map(vtext) }] as [string, Value]] : []),
      ["upsert", { t: "list", xs: upsert }],
    ],
  };
}

export function applyDelta(current: Value | undefined, delta: Value): Value {
  const rows = current?.t === "list" ? [...current.xs] : [];
  const drop = new Set((listOf(field(delta, "drop"))).flatMap((item) => (item.t === "text" ? [item.s] : [])));
  const upsert = listOf(field(delta, "upsert"));
  const kept = rows.filter((row) => !drop.has(rowKey(row)));
  for (const row of upsert) {
    const key = rowKey(row);
    const index = kept.findIndex((item) => rowKey(item) === key);
    if (index >= 0) kept[index] = row;
    else kept.push(row);
  }
  const order = field(delta, "order");
  if (order?.t === "list") {
    const at = new Map(order.xs.map((key, index) => [key.t === "text" ? key.s : "", index]));
    kept.sort((a, b) => (at.get(rowKey(a)) ?? Infinity) - (at.get(rowKey(b)) ?? Infinity));
  }
  return { t: "list", xs: kept };
}

function text(value: Value, name: string): string {
  const found = field(value, name);
  return found?.t === "text" ? found.s : "";
}
