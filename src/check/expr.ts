import { fail } from "../errors/errors.ts";
import { slipInFile } from "../errors/suggest.ts";
import type { SExpr } from "../syntax/expr.ts";
import { childExprs } from "./walk.ts";
import type { Program } from "./program.ts";

// A secret that is a database: `connect("memory://...")` or `postgres(env("..."))`.
// A secret that is a connection to a database: the memory stand-in, or a database a program reads and writes.
export function isDatabase(source: string): boolean {
  return source === "connect" || source === "postgres" || source === "mysql" || source === "sqlite";
}

// Where a statement's text holds a `;` that is not inside quotes and not at its end: a second statement, which no
// database runs as part of the first.
export function secondStatement(sql: string): number {
  const text = sql.replace(/;\s*$/, "");
  let quote = "";
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (quote) {
      if (c === quote) quote = "";
    } else if (c === "'" || c === '"') quote = c;
    else if (c === ";") return i;
  }
  return -1;
}

export function isConnection(prog: Program, recv: SExpr): boolean {
  if (recv.k !== "name") return false;
  const secret = prog.secrets.find((item) => item.name === recv.n);
  return !!secret && isDatabase(secret.source);
}

// A secret that is another system the program sends to: a model, `model(...)`, or a service over HTTP, `http(...)`.
export function isOutside(source: string): boolean {
  return source === "model" || source === "http";
}

// The secret a call goes outside through and waits for: a query of a database, or a call to a model or a service.
export function waitsOn(prog: Program, e: SExpr): (Program["secrets"][number]) | undefined {
  if (e.k !== "method" || e.recv.k !== "name") return undefined;
  const name = e.recv.n;
  const secret = prog.secrets.find((item) => item.name === name);
  if (!secret) return undefined;
  if (isDatabase(secret.source)) return e.name === "query" || e.name === "one" ? secret : undefined;
  return isOutside(secret.source) ? secret : undefined;
}

export function checkValueExpr(e: SExpr, prog: Program) {
  if (e.k === "text" && Buffer.byteLength(e.s) > 4096) fail(e.span, "text is over the byte ceiling");
  if (e.k === "binop" && (e.op === "==" || e.op === "!=") && (isOptionExpr(e.a) || isOptionExpr(e.b))) {
    fail(e.span, "== is not defined on Option");
  }
  if (e.k === "call" && prog.views.has(e.name)) fail(e.span, `${e.name} is a view, not a message`);
  if (e.k === "call" && prog.messages.has(e.name) && e.args.length !== 1) fail(e.span, `message ${e.name} takes the record`);
  if (e.k === "name" && /^[A-Z]/.test(e.n) && e.n !== "Id" && e.n !== "Int" && !prog.tags.has(e.n)) {
    const near = slipInFile(e.span, e.n, prog.tags.keys());
    fail(e.span, `unknown tag ${e.n}`, near.help, near.replace);
  }
  if (e.k === "is" && e.pattern.k === "tag" && !prog.tags.has(e.pattern.name)) {
    const near = slipInFile(e.span, e.pattern.name, prog.tags.keys());
    fail(e.span, `unknown tag ${e.pattern.name}`, near.help, near.replace);
  }
  if (e.k === "method" && (e.name === "query" || e.name === "one") && isConnection(prog, e.recv)) {
    if (e.args[0]?.k !== "text") fail(e.span, "a query is a literal and its parameters stay separate");
    if (secondStatement(e.args[0].s) >= 0) fail(e.args[0].span, "a query is one statement, and a ; starts another", "run each statement on its own");
    const secret = prog.secrets.find((item) => e.recv.k === "name" && item.name === e.recv.n)!;
    if (secret.source !== "connect" && !e.kind) fail(e.span, `a query of ${secret.name} names the kind of its rows, which are checked against it`, `${secret.name}.${e.name}[Row]("select ...")`);
    if (e.name === "one" && !e.kind) fail(e.span, "one names the kind of the row it gives", `${secret.name}.one[Row]("select ...")`);
    if (secret.source !== "connect" && !/^\s*(select|with)\b/i.test(e.args[0].s)) fail(e.args[0].span, "a query reads: it is a select", "a write to a database is a message, sent when the event is on disk");
  }
  if (e.k === "method" && e.recv.k === "name" && (e.recv.n === "Id" || (e.recv.n === "Int" && !prog.tags.has("Int")))) {
    for (const arg of e.args) checkValueExpr(arg, prog);
    return;
  }
  for (const child of childExprs(e)) checkValueExpr(child, prog);
}

export function rejectIdNew(e: SExpr) {
  if (e.k === "method" && e.name === "new" && e.recv.k === "name" && e.recv.n === "Id") {
    fail(e.span, "Id.new is only available inside an effect");
  }
}

function isOptionExpr(e: SExpr): boolean {
  return e.k === "none" || e.k === "some" || e.k === "index";
}
