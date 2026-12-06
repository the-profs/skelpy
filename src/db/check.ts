// `skelpy check --db`: each statement of a program, asked of the database it names before the program runs. The
// database analyzes each one without running it, and says the kinds of its values and of its columns, which are held
// against the record the query names and the values the program gives. What the row check would find at run time,
// a missing column, a column of another kind, a column that may be NULL, is found here first.
import type { Program } from "../check/program.ts";
import type { Ty } from "../check/types.ts";
import type { Span } from "../errors/errors.ts";
import type { SExpr, SType } from "../syntax/expr.ts";
import type { Stmt } from "../syntax/parser.ts";
import { walkStmts } from "../check/walk.ts";

// A statement of the program: the connection, the text, and for a query the record its rows are read as.
export type Statement = { db: string; sql: string; kind?: string; write: boolean; params: Ty[]; at: Span };

// What a database says of a statement it analyzed: the type of each value, and of each column a query gives.
// `nullable` is null when the database cannot tell, as for a column it computes. `labels` are the values of an enum.
export type Column = { name: string; type: string; nullable: boolean | null; labels?: string[] };
// `enums` are the types among the values that are enums of the database, which take a text.
// `boolFromInt` is a database that keeps a Bool as 0 or 1. A type that is "" is one the database does not say.
// `dialect` says how to write what a hint suggests.
export type Description = { params: string[]; columns: Column[]; enums?: string[]; boolFromInt?: boolean; dialect?: "postgres" | "mysql" | "sqlite" };

export function statementsOf(prog: Program): Statement[] {
  const out: Statement[] = [];
  const connection = (name: string) => prog.secrets.find((secret) => secret.name === name && secret.source !== "env");
  const kindOf = (e: SExpr): Ty => prog.types.get(e) ?? { k: "any" };
  for (const effect of prog.effects.values()) {
    walkStmts(effect.body, (e) => {
      if (e.k !== "method" || (e.name !== "query" && e.name !== "one") || e.recv.k !== "name") return;
      const secret = connection(e.recv.n);
      const sql = e.args[0];
      if (!secret || sql?.k !== "text") return;
      out.push({ db: secret.name, sql: sql.s, ...(e.kind ? { kind: e.kind.name } : {}), write: false, params: e.args.slice(1).map(kindOf), at: e.span });
    });
    const visit = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "after" && stmt.exec) {
          const secret = connection(stmt.exec.conn);
          const sql = stmt.args[0];
          if (secret && sql?.k === "text") out.push({ db: secret.name, sql: sql.s, write: true, params: stmt.args.slice(1).map(kindOf), at: stmt.span });
        }
        if (stmt.k === "if") {
          visit(stmt.then);
          visit(stmt.else);
        }
        if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") visit(stmt.body);
      }
    };
    visit(effect.body);
  }
  return out;
}

const INTEGER = ["smallint", "integer", "bigint"];
const isText = (type: string) => type === "text" || type === "name" || type === "citext" || type.startsWith("character");

// The kinds of the database that a field of a record is read from, and what to write instead when it is not one.
function readsAs(prog: Program, type: SType, column: Column, boolFromInt: boolean, mysql: boolean): string | null {
  const name = type.name === "Option" ? type.arg!.name : type.name;
  const t = column.type;
  if (t === "") return null;
  switch (name) {
    case "Int":
      if (INTEGER.includes(t)) return null;
      return t === "numeric" || t.startsWith("numeric(") ? `a numeric may hold a fraction; read it as a whole number, ${mysql ? `cast(${column.name} as signed)` : "::bigint"}` : `an Int is read from an integer, and ${column.name} is ${t}`;
    case "Money":
      if (INTEGER.includes(t)) return null;
      return t.startsWith("numeric") || t === "money" || t === "double precision" || t === "real" ? `an amount is read as whole cents; read ${column.name} as ${mysql ? `cast(round(${column.name} * 100) as signed)` : `round(${column.name} * 100)::bigint`}, or keep cents in the table` : `an amount is read from whole cents, and ${column.name} is ${t}`;
    case "Text":
      return isText(t) || column.labels ? null : `a Text is read from text, and ${column.name} is ${t}; read it as ${column.name}::text`;
    case "Bool":
      return t === "boolean" || (boolFromInt && INTEGER.includes(t)) ? null : `a Bool is read from a boolean, and ${column.name} is ${t}`;
    case "Id":
      // A uuid, or its text, or its 16 bytes, as SQLite keeps it.
      return t === "uuid" || t === "bytea" || isText(t) ? null : `an Id is read from a uuid, and ${column.name} is ${t}`;
    case "Time":
      if (t === "timestamp with time zone" || t === "bigint") return null;
      if (t === "timestamp without time zone") return mysql ? `${column.name} is a DATETIME, which has no zone and is no instant; keep a TIMESTAMP, or milliseconds` : `${column.name} is a time without a zone, which is no instant; read it as ${column.name} at time zone 'UTC', or keep a timestamptz`;
      return `a Time is read from a timestamptz or from milliseconds, and ${column.name} is ${t}`;
    default: {
      const found = prog.enums.get(name);
      if (!found) return null;
      const tags = new Set(found.tags.map((tag) => tag.slice(tag.lastIndexOf(".") + 1)));
      if (column.labels) {
        const strange = column.labels.filter((label) => !tags.has(label));
        return strange.length ? `${column.name} may hold ${strange.map((label) => `'${label}'`).join(", ")}, which ${strange.length === 1 ? "is not a tag" : "are not tags"} of ${name}` : null;
      }
      return isText(t) ? null : `a tag is read from text or an enum, and ${column.name} is ${t}`;
    }
  }
}

// The kinds of the database that a value of the program is given as, by what the driver sends for it.
function givenAs(ty: Ty, type: string, labels: boolean, n: number): string | null {
  switch (ty.k) {
    case "any":
      return null;
    case "opt":
      return givenAs(ty.of, type, labels, n);
    case "int":
    case "money":
      return INTEGER.includes(type) || type.startsWith("numeric") ? null : `a whole number is given where ${type} is asked for`;
    case "text":
      return isText(type) || labels ? null : `a Text is given where ${type} is asked for`;
    case "tag":
      return isText(type) || labels ? null : `a tag is given as its name, where ${type} is asked for`;
    case "bool":
      return type === "boolean" ? null : `a Bool is given where ${type} is asked for`;
    case "id":
      return type === "uuid" || isText(type) ? null : `an Id is given as a uuid, where ${type} is asked for`;
    case "time":
      if (type === "bigint") return null;
      return type.startsWith("timestamp") ? `a Time is given as milliseconds; write to_timestamp($${n} / 1000.0)` : `a Time is given as milliseconds, where ${type} is asked for`;
    default:
      return `a ${ty.k} is not given to a database`;
  }
}

// What is wrong with a statement, by what the database said of it: one line for each mistake, none when it is right.
export function problemsOf(prog: Program, statement: Statement, description: Description): string[] {
  const problems: string[] = [];
  const enums = new Set(description.enums ?? []);
  statement.params.forEach((ty, i) => {
    const type = description.params[i];
    if (type === undefined || type === "") return;
    const wrong = givenAs(ty, type, enums.has(type), i + 1);
    if (wrong) problems.push(`$${i + 1}: ${wrong}`);
  });
  if (description.params.length > statement.params.length) {
    problems.push(`the statement asks for ${description.params.length} values, and is given ${statement.params.length}`);
  }
  if (statement.write || !statement.kind) return problems;
  const record = prog.records.get(statement.kind);
  if (!record) return problems;
  const columns = new Map(description.columns.map((column) => [column.name, column]));
  for (const field of record.fields) {
    const column = columns.get(field.name);
    if (!column) {
      if (field.type.name !== "Option") problems.push(`no column ${field.name}, which ${record.name} asks for`);
      continue;
    }
    const wrong = readsAs(prog, field.type, column, description.boolFromInt ?? false, description.dialect === "mysql");
    if (wrong) problems.push(wrong);
    if (field.type.name !== "Option" && column.nullable === true) problems.push(`${field.name} may be NULL, and is not an Option of ${record.name}; make the field an Option, or the column not null`);
  }
  for (const column of description.columns) {
    if (!record.fields.some((field) => field.name === column.name)) problems.push(`a column ${column.name}, which is not a field of ${record.name}`);
  }
  return problems;
}
