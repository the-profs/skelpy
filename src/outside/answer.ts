// What a model or a service answered, read as the kind a call names: `crm.get[Order](path)` reads the answer as JSON,
// one record or a list of them, each checked field by field as a row of a database is, before the program sees it.
// What the program sends is read back: an amount as `{ "amount": "12.50", "currency": "EUR" }` or a whole number of
// cents, and an Id as its 32 hex digits or a uuid.
import type { Program } from "../check/program.ts";
import { QUERY_ROWS, RowError, rowValue, type Cell, type Row } from "../db/driver.ts";
import type { SType } from "../syntax/expr.ts";
import type { Value } from "../value/value.ts";

export function answerValue(prog: Program, kind: SType, text: string, at: string): Value {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    throw new RowError(`${at} is not JSON`);
  }
  const list = kind.name === "List" && kind.arg ? kind.arg : null;
  const record = (list ?? kind).name;
  const one = (item: unknown, where: string): Value => {
    if (typeof item !== "object" || item === null || Array.isArray(item)) throw new RowError(`${where} is not an object, which ${record} is read from`);
    return rowValue(prog, record, rowOf(prog, record, item as Record<string, unknown>, where), where);
  };
  if (!list) return one(data, at);
  if (!Array.isArray(data)) throw new RowError(`${at} is not a list, which List[${record}] is read from`);
  if (data.length > QUERY_ROWS) throw new RowError(`${at} holds more than ${QUERY_ROWS} items`);
  return { t: "list", xs: data.map((item, i) => one(item, `item ${i + 1} of ${at}`)) };
}

// The fields of a JSON object as the cells of a row: an amount and an Id written as the program sends them are made
// what a row holds, and anything else is left for the row's own check.
function rowOf(prog: Program, record: string, item: Record<string, unknown>, where: string): Row {
  const row: Row = {};
  const fields = prog.records.get(record)?.fields ?? [];
  for (const [name, cell] of Object.entries(item)) {
    const type = fields.find((field) => field.name === name)?.type;
    const inner = type?.name === "Option" ? type.arg : type;
    row[name] = inner ? cellOf(inner, cell, `${name} of ${where}`) : (cell as Cell);
  }
  return row;
}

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
