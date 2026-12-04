import { equal, rec, type Value } from "../value/value.ts";

export type Row = Map<string, Value>;
export type Database = Map<string, Row[]>;

export function runQuery(db: Database, sql: string, params: Value[]): Value {
  if (/['"`+]|\|\|/.test(sql)) throw new Error("a query cannot build a command");
  const text = sql.trim().replace(/\s+/g, " ");
  const head = text.slice(0, 6).toLowerCase();
  if (head === "select") return list(select(db, text, params));
  if (head === "insert") return list(insert(db, text, params));
  if (head.startsWith("update")) return list(update(db, text, params));
  if (head.startsWith("delete")) return list(remove(db, text, params));
  throw new Error("unsupported query");
}

function select(db: Database, sql: string, params: Value[]): Row[] {
  const match = /^select (.+) from ([A-Za-z_][A-Za-z0-9_]*)(?: where (.+))?$/i.exec(sql);
  if (!match) throw new Error("unsupported query");
  const columns = match[1]!.trim() === "*" ? null : match[1]!.split(",").map((name) => name.trim());
  const rows = table(db, match[2]!).filter((row) => matches(row, match[3], params));
  if (!columns) return rows.map((row) => new Map(row));
  return rows.map((row) => {
    const next = new Map<string, Value>();
    for (const name of columns) {
      if (!row.has(name)) throw new Error(`missing column ${name}`);
      next.set(name, row.get(name)!);
    }
    return next;
  });
}

function insert(db: Database, sql: string, params: Value[]): Row[] {
  const match = /^insert into ([A-Za-z_][A-Za-z0-9_]*) \(([^)]+)\) values \(([^)]+)\)$/i.exec(sql);
  if (!match) throw new Error("unsupported query");
  const names = match[2]!.split(",").map((name) => name.trim());
  const values = match[3]!.split(",").map((token) => bind(token.trim(), params));
  if (names.length !== values.length) throw new Error("insert columns do not match values");
  const row = new Map<string, Value>();
  names.forEach((name, index) => row.set(name, values[index]!));
  table(db, match[1]!).push(row);
  return [row];
}

function update(db: Database, sql: string, params: Value[]): Row[] {
  const match = /^update ([A-Za-z_][A-Za-z0-9_]*) set ([A-Za-z_][A-Za-z0-9_]*) = (\$\d+)(?: where (.+))?$/i.exec(sql);
  if (!match) throw new Error("unsupported query");
  const value = bind(match[3]!, params);
  const rows = table(db, match[1]!).filter((row) => matches(row, match[4], params));
  for (const row of rows) row.set(match[2]!, value);
  return rows;
}

function remove(db: Database, sql: string, params: Value[]): Row[] {
  const match = /^delete from ([A-Za-z_][A-Za-z0-9_]*)(?: where (.+))?$/i.exec(sql);
  if (!match) throw new Error("unsupported query");
  const rows = table(db, match[1]!);
  const gone = rows.filter((row) => matches(row, match[2], params));
  db.set(match[1]!, rows.filter((row) => !matches(row, match[2], params)));
  return gone;
}

function table(db: Database, name: string): Row[] {
  let rows = db.get(name);
  if (!rows) {
    rows = [];
    db.set(name, rows);
  }
  return rows;
}

function matches(row: Row, where: string | undefined, params: Value[]): boolean {
  if (!where) return true;
  return where.split(/\s+and\s+/i).every((part) => {
    const match = /^([A-Za-z_][A-Za-z0-9_]*) = (\$\d+)$/.exec(part.trim());
    if (!match) throw new Error("a query condition must be a column compared with $n");
    return equal(row.get(match[1]!) ?? { t: "none" }, bind(match[2]!, params));
  });
}

function bind(token: string, params: Value[]): Value {
  const match = /^\$(\d+)$/.exec(token);
  if (!match) throw new Error("a query parameter must be $n");
  const value = params[Number(match[1]) - 1];
  if (!value) throw new Error("missing query parameter");
  return value;
}

function list(rows: Row[]): Value {
  return { t: "list", xs: rows.map((row) => rec(Object.fromEntries(row))) };
}
