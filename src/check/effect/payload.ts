import { fail } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Stmt } from "../../syntax/parser.ts";
import type { Program } from "../program.ts";
import { anyStmt, innerBlocks } from "../walk.ts";

export function checkPayload(effect: Item & { k: "effect" }, prog: Program) {
  const walk = (stmts: Stmt[], bound: Map<string, "row" | "record">) => {
    for (const stmt of stmts) {
      if (stmt.k === "let") {
        const kind = payloadKind(stmt.expr, prog, bound);
        if (kind) bound.set(stmt.name, kind);
      }
      if (stmt.k === "after" && stmt.key) {
        for (const arg of stmt.args) rejectPayload(arg, bound, prog);
        if (stmt.then) for (const arg of stmt.then.args) rejectPayload(arg, bound, prog);
        if (stmt.compensate) for (const arg of stmt.compensate.args) rejectPayload(arg, bound, prog);
      }
      // Each branch of an `if` binds its own names; the other blocks bind the body's.
      for (const block of innerBlocks(stmt)) walk(block, stmt.k === "if" ? new Map(bound) : bound);
    }
  };
  walk(effect.body, new Map());
}

function payloadKind(expr: SExpr, prog: Program, bound: Map<string, "row" | "record">): "row" | "record" | null {
  if (expr.k === "record") return "record";
  if (expr.k === "field" && carriesRow(expr.a, prog, bound)) return "row";
  if (expr.k === "index" && expr.a.k === "name" && prog.shared.get(expr.a.n)?.init.k === "list") return "row";
  if (expr.k === "name") return bound.get(expr.n) ?? null;
  return null;
}

function carriesRow(expr: SExpr, prog: Program, bound: Map<string, "row" | "record">): boolean {
  if (expr.k === "call" && prog.messages.has(expr.name)) return false;
  if (expr.k === "index" && expr.a.k === "name" && prog.shared.get(expr.a.n)?.init.k === "list") return true;
  if (expr.k === "field") return carriesRow(expr.a, prog, bound);
  if (expr.k === "name") return bound.has(expr.n);
  return false;
}

function rejectPayload(expr: SExpr, bound: Map<string, "row" | "record">, prog: Program) {
  if (expr.k === "call" && prog.messages.has(expr.name)) return;
  if (expr.k === "call" && prog.views.has(expr.name)) fail(expr.span, `${expr.name} is a view, not a message`);
  if (expr.k === "record") fail(expr.span, "a record needs a message");
  if (carriesRow(expr, prog, bound)) fail(expr.span, "a row needs a message");
  if (expr.k === "list") for (const item of expr.xs) rejectPayload(item, bound, prog);
}

export function checkCrossings(effect: Item & { k: "effect" }, prog: Program) {
  const seen = new Set<string>();
  // The items of the `for`s a statement is in: a field of one, `line.id`, is a key, one for each item.
  const items = new Set<string>();
  const walk = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "after" && stmt.then && !stmt.exec && !stmt.key) fail(stmt.span, "then follows a message that is taken once, so the message names a key", `after 0.ms ${stmt.name}(...) key k then ${stmt.then.name}(...) else ${stmt.then.name}_refused(...)`);
      if (stmt.k === "after" && stmt.exec && !stmt.key) fail(stmt.span, `a write to ${stmt.exec.conn} names a key, so it is done once`, `after 0.ms ${stmt.name}("...", x) key x else failed(x)`);
      if (stmt.k === "after" && (stmt.key || stmt.compensate)) {
        if (!stmt.key) fail(stmt.span, "a crossing names a key");
        if (!stmt.compensate) fail(stmt.span, "a crossing names the effect that runs if the other rejects");
        if (!crossingKey(stmt.key, effect, items)) fail(stmt.key.span, "a crossing key is a literal Text or Int, caller, a parameter of the kind Text, Int, or Id, a name bound by let x = Id.new(), or a field of the item of a for");
        if (!stmt.exec && !prog.effects.has(stmt.name)) fail(stmt.span, `unknown effect ${stmt.name}`);
        if (stmt.then && !prog.effects.has(stmt.then.name)) fail(stmt.span, `unknown effect ${stmt.then.name}`);
        if (!prog.effects.has(stmt.compensate.name)) fail(stmt.span, `unknown effect ${stmt.compensate.name}`);
        const mark = crossingMark(stmt.key);
        // The same key to two effects is two keys. To one effect twice it is a mistake.
        const scoped = mark ? `${stmt.name}|${mark}` : null;
        if (scoped) {
          if (seen.has(scoped)) fail(stmt.span, "a crossing key is used twice");
          seen.add(scoped);
        }
      }
      if (stmt.k === "for") items.add(stmt.item);
      for (const block of innerBlocks(stmt)) walk(block);
      if (stmt.k === "for") items.delete(stmt.item);
    }
  };
  walk(effect.body);
}

// A key that is a fresh `Id` names one intention. It is chosen once in the commit and the message
// keeps it, so a delivery that is repeated carries the same key.
function freshId(stmts: Stmt[], name: string): boolean {
  return anyStmt(stmts, (stmt) => {
    if (stmt.k !== "let") return false;
    const e = stmt.expr;
    return stmt.name === name && e.k === "method" && e.recv.k === "name" && e.recv.n === "Id" && e.name === "new" && e.args.length === 0;
  });
}

function crossingKey(expr: SExpr, effect: Item & { k: "effect" }, items: ReadonlySet<string>): boolean {
  if (expr.k === "text" || expr.k === "int") return true;
  if (expr.k === "field" && expr.a.k === "name" && items.has(expr.a.n)) return true;
  if (expr.k !== "name") return false;
  if (expr.n === "caller") return true;
  if (freshId(effect.body, expr.n)) return true;
  const param = effect.params.find((item) => item.name === expr.n);
  return param?.type.name === "Text" || param?.type.name === "Int" || param?.type.name === "Id";
}

function crossingMark(expr: SExpr): string | null {
  if (expr.k === "text") return `t:${expr.s}`;
  if (expr.k === "int") return `i:${expr.n}`;
  if (expr.k === "name") return `n:${expr.n}`;
  return null;
}
