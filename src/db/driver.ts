// A connection to a database (docs/design/databases.md). A driver reads rows; what a row holds is checked against
// the record the query names before the program sees it, as the arguments of a call are checked against an effect.
import type { Program } from "../check/program.ts";
import type { SType } from "../syntax/expr.ts";
import { idKey, idOfHex, rec, vbool, vint, vtext, NONE, type Value } from "../value/value.ts";
import type { Description } from "./check.ts";

// What a column holds as a driver gives it: a value of the language from the memory driver, or a value of JavaScript
// from a database.
export type Cell = Value | string | number | bigint | boolean | null | Date | Uint8Array;
export type Row = Record<string, Cell>;

export type Driver = {
  // A driver that answers at once runs inside the effect; one that waits suspends it until the rows are there.
  read(sql: string, params: Value[], limit: number): Row[] | Promise<Row[]>;
  // A write, once by its key: the statement and the key go into one transaction of the database, so a key already
  // there is not run again. `done` when it ran now or ran before with the same hash, `conflict` when the key ran
  // with another hash. A failure throws a WriteError, which says whether trying again may help.
  exec?(sql: string, params: Value[], key: string, hash: string): Written | Promise<Written>;
  // A statement analyzed and not run, for `skelpy check --db`: the kinds of its values and of its columns. A
  // statement the database cannot analyze throws, with what the database said.
  describe?(sql: string, write: boolean): Promise<Description>;
  // How the values of its columns are told apart where a database has fewer kinds than the language.
  cells?: CellMode;
  // How many writes it takes at once. The others wait in the outbox, in their order, and are sent as these end.
  writers?: number;
  close?(): Promise<void> | void;
};

export type Written = "done" | "conflict";

// `boolFromInt`: a Bool is a whole number, 0 or 1, as SQLite and MySQL keep it. `idAsBytes`: an Id is given as its
// 16 bytes, as a database with no uuid keeps it.
export type CellMode = { boolFromInt?: boolean; idAsBytes?: boolean };

// A write that failed. `retry` when the database could not be reached or was busy and the same write may succeed
// later; otherwise the database refused the statement (a constraint, a type, a mistake in it) and it never will.
export class WriteError extends Error {
  constructor(message: string, readonly retry: boolean) {
    super(message);
  }
}

// The table that holds the key of each write that was done, made the first time a program writes, if it is not there.
export const DONE_TABLE = "skelpy_done";

// The most rows a query gives. A query that would give more fails, so a screen cannot pull a whole table by mistake.
export const QUERY_ROWS = 1000;

// What a call waits for: the rows of a query, or the text another system answers.
export type Waited = Row[] | string;

// An effect that asked for rows, or for an answer of a model or a service, that are not there yet. The call is run
// again, from its start, once they are: an effect that waits writes no shared state, so running it again changes
// nothing but what it reads.
export class Suspend extends Error {
  constructor(readonly key: string, readonly answer: Promise<Waited>) {
    super("waiting on the outside");
  }
}

// A row that is not what its record says: the call fails, and the server log says which column and why.
export class RowError extends Error {}

function isValue(cell: Cell): cell is Value {
  return typeof cell === "object" && cell !== null && !(cell instanceof Date) && !(cell instanceof Uint8Array) && "t" in cell;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function cellValue(prog: Program, type: SType, cell: Cell, where: string, mode: CellMode = {}): Value {
  if (type.name === "Option") {
    if (cell === null || (isValue(cell) && cell.t === "none")) return NONE;
    if (isValue(cell) && cell.t === "some") return cell;
    return { t: "some", v: cellValue(prog, type.arg!, cell, where, mode) };
  }
  if (cell === null) throw new RowError(`${where} is NULL, and is not an Option`);
  if (isValue(cell)) {
    // A row of the memory stand-in holds values already, which are checked as a database's are.
    const kinds: Record<string, Value["t"]> = { Int: "int", Text: "text", Bool: "bool", Money: "money", Id: "id", Time: "int" };
    const expected = kinds[type.name] ?? (prog.enums.has(type.name) ? "tag" : undefined);
    if (cell.t !== expected) throw new RowError(`${where} is a ${cell.t}, where ${type.name} is asked for`);
    return cell;
  }
  const wrong = (what: string) => new RowError(`${where} is ${what}, where ${type.name}${type.arg ? `[${type.arg.name}]` : ""} is asked for`);
  const integer = (): bigint => {
    if (typeof cell === "bigint") return cell;
    if (typeof cell === "number" && Number.isSafeInteger(cell)) return BigInt(cell);
    if (typeof cell === "string" && /^-?\d+$/.test(cell)) return BigInt(cell);
    throw wrong(typeof cell === "number" ? `the number ${cell}, which is not a whole one` : `a ${typeof cell}`);
  };
  switch (type.name) {
    case "Int": {
      const n = integer();
      if (n < -(1n << 63n) || n >= 1n << 63n) throw wrong("outside 64 bits");
      return vint(n);
    }
    case "Text":
      if (typeof cell !== "string") throw wrong(`a ${typeof cell}`);
      return vtext(cell);
    case "Bool":
      if (mode.boolFromInt && (cell === 0n || cell === 1n || cell === 0 || cell === 1)) return vbool(cell === 1n || cell === 1);
      if (typeof cell !== "boolean") throw wrong(typeof cell === "bigint" || typeof cell === "number" ? `the number ${cell}` : `a ${typeof cell}`);
      return vbool(cell);
    case "Money":
      // An amount is read as whole cents, so no float enters.
      return { t: "money", cents: integer(), cur: (type.arg?.name ?? "").toUpperCase() };
    case "Time":
      if (cell instanceof Date) return vint(BigInt(cell.getTime()));
      return vint(integer());
    case "Id": {
      if (cell instanceof Uint8Array && cell.length === 16) return { t: "id", b: new Uint8Array(cell) };
      if (typeof cell === "string" && UUID.test(cell)) return idOfHex(cell.replace(/-/g, ""))!;
      throw wrong("not a uuid");
    }
    default: {
      const found = prog.enums.get(type.name);
      if (found && typeof cell === "string") {
        const tag = found.tags.find((one) => one.slice(one.lastIndexOf(".") + 1) === cell);
        if (tag) return { t: "tag", name: tag };
        throw wrong(`"${cell}", which is not a tag of ${type.name}`);
      }
      throw wrong(`a ${typeof cell}`);
    }
  }
}

// A row read as the record a query names: every field from its column, and no column left that is not a field.
export function rowValue(prog: Program, kind: string, row: Row, at: string, mode: CellMode = {}): Value {
  const record = prog.records.get(kind);
  if (!record) throw new RowError(`${kind} is not a record`);
  const fields: Record<string, Value> = {};
  for (const field of record.fields) {
    if (!Object.hasOwn(row, field.name)) {
      if (field.type.name === "Option") {
        fields[field.name] = NONE;
        continue;
      }
      throw new RowError(`${at} has no column ${field.name}, which ${kind} asks for`);
    }
    fields[field.name] = cellValue(prog, field.type, row[field.name]!, `${field.name} of ${at}`, mode);
  }
  for (const column of Object.keys(row)) {
    if (!record.fields.some((field) => field.name === column)) throw new RowError(`${at} has a column ${column}, which is not a field of ${kind}`);
  }
  return { ...rec(fields), type: kind, ver: prog.version.get(kind) ?? 1 };
}

// A parameter as a database takes it: a number, a text, a truth, cents, a uuid, or NULL. An Id is the text of a uuid,
// which PostgreSQL reads as its uuid, or its 16 bytes for a database that has no uuid and keeps one as binary(16).
export function paramCell(value: Value, idAsBytes = false): Cell {
  switch (value.t) {
    case "int":
      return value.n;
    case "text":
      return value.s;
    case "bool":
      return value.v;
    case "money":
      return value.cents;
    case "id": {
      if (idAsBytes) return new Uint8Array(value.b);
      const hex = idKey(value);
      return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
    }
    case "tag":
      return value.name.slice(value.name.lastIndexOf(".") + 1);
    case "none":
      return null;
    case "some":
      return paramCell(value.v, idAsBytes);
    default:
      throw new RowError(`a ${value.t} is not a parameter of a query`);
  }
}
