// What a model or a service answered, read as the kind a call names: `crm.get[Order](path)` reads the answer as JSON,
// a record, a list, or an Option, with records and lists inside, each checked field by field before the program sees
// it, a field of one value as a row's column is.
// What the program sends is read back: an amount as `{ "amount": "12.50", "currency": "EUR" }` or a whole number of
// cents, and an Id as its 32 hex digits or a uuid.
import type { Program } from "../check/program.ts";
import { cellValue, QUERY_ROWS, RowError, type Cell } from "../db/driver.ts";
import { showType } from "../syntax/show.ts";
import type { SType } from "../syntax/expr.ts";
import { NONE, rec, type Value } from "../value/value.ts";

export function answerValue(prog: Program, kind: SType, text: string, at: string): Value {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    throw new RowError(`${at} is not JSON`);
  }
  return jsonValue(prog, kind, data, at);
}

// A JSON value read as a kind: a record from an object, field by field, with no key that is not a field; a list from
// an array of at most 1000 items; an Option from null or what it holds; and a value of one field as a row's column.
function jsonValue(prog: Program, type: SType, data: unknown, where: string): Value {
  if (type.name === "Option") return data === null || data === undefined ? NONE : { t: "some", v: jsonValue(prog, type.arg!, data, where) };
  if (type.name === "List") {
    if (!Array.isArray(data)) throw new RowError(`${where} is not a list, which ${showType(type)} is read from`);
    if (data.length > QUERY_ROWS) throw new RowError(`${where} holds more than ${QUERY_ROWS} items`);
    return { t: "list", xs: data.map((item, i) => jsonValue(prog, type.arg!, item, `item ${i + 1} of ${where}`)) };
  }
  const record = prog.records.get(type.name);
  if (record) {
    if (typeof data !== "object" || data === null || Array.isArray(data)) throw new RowError(`${where} is not an object, which ${record.name} is read from`);
    const item = data as Record<string, unknown>;
    const fields: Record<string, Value> = {};
    for (const field of record.fields) {
      if (!Object.hasOwn(item, field.name)) {
        if (field.type.name !== "Option") throw new RowError(`${where} has no ${field.name}, which ${record.name} asks for`);
        fields[field.name] = NONE;
        continue;
      }
      fields[field.name] = jsonValue(prog, field.type, item[field.name], `${field.name} of ${where}`);
    }
    for (const key of Object.keys(item)) if (!record.fields.some((field) => field.name === key)) throw new RowError(`${where} has ${key}, which is not a field of ${record.name}`);
    return { ...rec(fields), type: record.name, ver: prog.version.get(record.name) ?? 1 };
  }
  if (data === null || data === undefined) throw new RowError(`${where} is null, and is not an Option`);
  return cellValue(prog, type, cellOf(type, data, where), where);
}

// What the program sends of an amount and an Id, made what a row's column holds.
function cellOf(type: SType, cell: unknown, where: string): Cell {
  if (cell === null) return null;
  if (type.name === "Money" && typeof cell === "object" && !Array.isArray(cell)) {
    const { amount, currency } = cell as { amount?: unknown; currency?: unknown };
    const cur = (type.arg?.name ?? "").toUpperCase();
    if (typeof amount !== "string" || !/^-?\d+(\.\d{1,2})?$/.test(amount)) throw new RowError(`${where} is an amount whose amount is not a number of at most two decimals`);
    if (typeof currency !== "string" || currency.toUpperCase() !== cur) throw new RowError(`${where} is in ${String(currency)}, where ${cur} is asked for`);
    const [whole, frac = ""] = amount.replace("-", "").split(".");
    const cents = BigInt(whole!) * 100n + BigInt(frac.padEnd(2, "0"));
    return amount.startsWith("-") ? -cents : cents;
  }
  if (type.name === "Id" && typeof cell === "string" && /^[0-9a-fA-F]{32}$/.test(cell)) {
    const bytes = new Uint8Array(16);
    for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(cell.slice(i * 2, i * 2 + 2), 16);
    return bytes;
  }
  if (typeof cell === "object") throw new RowError(`${where} is ${Array.isArray(cell) ? "a list" : "an object"}, which no field of a row holds`);
  return cell as Cell;
}
