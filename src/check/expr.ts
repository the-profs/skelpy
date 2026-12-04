import { fail } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import { childExprs } from "./walk.ts";
import type { Program } from "./program.ts";

export function checkValueExpr(e: SExpr, prog: Program) {
  if (e.k === "text" && Buffer.byteLength(e.s) > 4096) fail(e.span, "text is over the byte ceiling");
  if (e.k === "binop" && e.op === "/" && (moneyish(e.a, prog) || moneyish(e.b, prog))) fail(e.span, "money cannot be divided");
  if (e.k === "index" && e.i.k === "int" && e.a.k === "name" && prog.shared.get(e.a.n)?.init.k === "list") {
    fail(e.span, `${e.a.n} is indexed by Id`);
  }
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
  if (e.k === "method" && e.name === "query") {
    if (e.args[0]?.k !== "text") fail(e.span, "a query is a literal and its parameters stay separate");
    const recv = e.recv.k === "name" ? e.recv.n : "";
    const secret = prog.secrets.find((item) => item.name === recv);
    if (!secret || secret.source !== "connect") fail(e.span, "query is a method of a connect secret");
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

function moneyish(expr: SExpr, prog: Program): boolean {
  if (expr.k === "money" || expr.k === "currency") return true;
  if (expr.k === "name" && prog.shared.get(expr.n)?.init.k === "money") return true;
  if (expr.k === "field") {
    for (const record of prog.records.values()) {
      const field = record.fields.find((item) => item.name === expr.name);
      if (field?.type.name === "Money") return true;
    }
  }
  return false;
}
