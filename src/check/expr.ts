import { fail } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import { childExprs } from "./walk.ts";
import type { Program } from "./program.ts";

// A secret that is a database: `connect("memory://...")` or `postgres(env("..."))`.
export function isConnection(prog: Program, recv: SExpr): boolean {
  if (recv.k !== "name") return false;
  const secret = prog.secrets.find((item) => item.name === recv.n);
  return !!secret && (secret.source === "connect" || secret.source === "postgres");
}

export function checkValueExpr(e: SExpr, prog: Program) {
  if (e.k === "text" && Buffer.byteLength(e.s) > 4096) fail(e.span, "text is over the byte ceiling");
  if (e.k === "binop" && (e.op === "==" || e.op === "!=") && (isOptionExpr(e.a) || isOptionExpr(e.b))) {
    fail(e.span, "== is not defined on Option");
  }
  if (e.k === "call" && prog.views.has(e.name)) fail(e.span, `${e.name} is a view, not a message`);
  if (e.k === "call" && prog.messages.has(e.name) && e.args.length !== 1) fail(e.span, `message ${e.name} takes the record`);
  if (e.k === "name" && /^[A-Z]/.test(e.n) && e.n !== "Id" && !prog.tags.has(e.n)) {
    fail(e.span, `unknown tag ${e.n}`);
  }
  if (e.k === "is" && e.pattern.k === "tag" && !prog.tags.has(e.pattern.name)) {
    fail(e.span, `unknown tag ${e.pattern.name}`);
  }
  if (e.k === "method" && (e.name === "query" || e.name === "one") && isConnection(prog, e.recv)) {
    if (e.args[0]?.k !== "text") fail(e.span, "a query is a literal and its parameters stay separate");
    const secret = prog.secrets.find((item) => e.recv.k === "name" && item.name === e.recv.n)!;
    if (secret.source === "postgres" && !e.kind) fail(e.span, `a query of ${secret.name} names the kind of its rows, which are checked against it`, `${secret.name}.${e.name}[Row]("select ...")`);
    if (e.name === "one" && !e.kind) fail(e.span, "one names the kind of the row it gives", `${secret.name}.one[Row]("select ...")`);
    if (secret.source === "postgres" && !/^\s*(select|with)\b/i.test(e.args[0].s)) fail(e.args[0].span, "a query reads: it is a select", "a write to a database is a message, sent when the event is on disk");
  }
  if (e.k === "method" && e.recv.k === "name" && e.recv.n === "Id") {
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
