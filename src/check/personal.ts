import { fail, type Span } from "../errors.ts";
import type { SExpr } from "../expr.ts";
import type { Item, Stmt } from "../parser.ts";
import type { Program, QueueNeed } from "./program.ts";
import { childExprs } from "./walk.ts";

export function checkPersonal(prog: Program) {
  for (const record of prog.records.values()) {
    for (const field of record.fields) {
      if (field.personal && !record.fields.some((other) => other.name === field.personal)) {
        fail(record.span, `personal of ${field.personal} is not a field of ${record.name}`);
      }
    }
  }
  for (const effect of prog.effects.values()) {
    for (const param of effect.params) {
      if (!param.personal) continue;
      const known = param.personal === "caller" || effect.params.some((other) => other.name === param.personal);
      if (!known) fail(param.span, `personal of ${param.personal} is not known before the queues`);
    }
    const tainted = new Set(effect.params.filter((p) => p.personal).map((p) => p.name));
    const walk = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "let" && isTainted(stmt.expr, tainted, prog)) tainted.add(stmt.name);
        if (stmt.k === "result" && isTainted(stmt.expr, tainted, prog)) fail(stmt.span, "a personal value needs a personal field");
        if (stmt.k === "write" && isTainted(stmt.expr, tainted, prog)) checkPersonalWrite(stmt, tainted, prog);
        if (stmt.k === "after" || stmt.k === "stop" || stmt.k === "tell") {
          const args = stmt.k === "after" ? [...stmt.args, ...(stmt.compensate?.args ?? []), ...(stmt.key ? [stmt.key] : [])] : stmt.args;
          for (const arg of args) if (isTainted(arg, tainted, prog)) fail(stmt.span, "a personal value needs a personal field");
        }
        if (stmt.k === "if") {
          if (isTainted(stmt.cond, tainted, prog) && stmtsHave(stmt.then.concat(stmt.else), (s) => s.k === "reject" || s.k === "tell")) {
            fail(stmt.span, "a personal condition cannot reject or tell");
          }
          walk(stmt.then);
          walk(stmt.else);
        }
        if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") walk(stmt.body);
      }
    };
    walk(effect.body);
    checkDeclassify(effect, prog);
  }
}

function checkDeclassify(effect: Item & { k: "effect" }, prog: Program) {
  const folds = new Map<string, SExpr & { k: "fold" }>();
  const remember = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "let" && stmt.expr.k === "fold") folds.set(stmt.name, stmt.expr);
      if (stmt.k === "if") {
        remember(stmt.then);
        remember(stmt.else);
      }
    }
  };
  remember(effect.body);
  const visit = (expr: SExpr) => {
    if (expr.k === "declassify") {
      const fold = expr.expr.k === "fold" ? expr.expr : expr.expr.k === "name" ? folds.get(expr.expr.n) : undefined;
      if (!fold) fail(expr.span, "declassify needs a fold");
      if (fold.list.k !== "name" || !effect.locks.includes(fold.list.n)) fail(expr.span, "declassify fold must lock its collection");
      if (!mentionsPersonalField(fold.body, prog)) fail(expr.span, "declassify needs a personal aggregate");
      if (leaksRow(fold.body)) fail(expr.span, "declassify cannot publish a single row");
    }
    for (const child of childExprs(expr)) visit(child);
  };
  const walkExprStmts = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "let" || stmt.k === "write" || stmt.k === "allow" || stmt.k === "expect") visit(stmt.expr);
      if (stmt.k === "if") {
        visit(stmt.cond);
        walkExprStmts(stmt.then);
        walkExprStmts(stmt.else);
      }
    }
  };
  walkExprStmts(effect.body);
}

function mentionsPersonalField(expr: SExpr, prog: Program): boolean {
  if (expr.k === "field" && personalField(prog, expr.name)) return true;
  return childExprs(expr).some((child) => mentionsPersonalField(child, prog));
}

function leaksRow(expr: SExpr): boolean {
  if (expr.k === "field") return true;
  if (expr.k === "binop" && (expr.op === "==" || expr.op === "!=")) return true;
  if (expr.k === "if") return leaksRow(expr.then) || leaksRow(expr.else);
  return false;
}

function checkPersonalWrite(stmt: Stmt & { k: "write" }, tainted: Set<string>, prog: Program) {
  const shaped = stmt.expr.k === "record" || stmt.expr.k === "list";
  if (shaped) {
    checkShape(stmt.expr, tainted, prog);
    return;
  }
  const last = stmt.path.steps.at(-1);
  if (last?.k === "field" && personalField(prog, last.name)) return;
  fail(stmt.span, "a personal value needs a personal field");
}

function checkShape(e: SExpr, tainted: Set<string>, prog: Program) {
  if (e.k === "list") {
    for (const item of e.xs) checkShape(item, tainted, prog);
    return;
  }
  if (e.k !== "record") {
    if (isTainted(e, tainted, prog)) fail(e.span, "a personal value needs a personal field");
    return;
  }
  const record = prog.records.get(e.name);
  for (const field of e.fields) {
    const decl = record?.fields.find((item) => item.name === field.name);
    if (isTainted(field.value, tainted, prog) && !decl?.personal && field.value.k !== "record" && field.value.k !== "list") {
      fail(field.value.span, "a personal value needs a personal field");
    }
    if (field.value.k === "record" || field.value.k === "list") checkShape(field.value, tainted, prog);
  }
}

function isTainted(e: SExpr, names: Set<string>, prog: Program): boolean {
  switch (e.k) {
    case "name":
      return names.has(e.n);
    case "field":
      return personalField(prog, e.name) || isTainted(e.a, names, prog);
    case "unop":
      return isTainted(e.a, names, prog);
    case "binop":
      return isTainted(e.a, names, prog) || isTainted(e.b, names, prog);
    case "list":
      return e.xs.some((item) => isTainted(item, names, prog));
    case "record":
      return e.fields.some((field) => isTainted(field.value, names, prog));
    case "fold":
      return isTainted(e.list, names, prog) || isTainted(e.init, names, prog) || isTainted(e.body, names, prog);
    case "if":
      return isTainted(e.cond, names, prog) || isTainted(e.then, names, prog) || isTainted(e.else, names, prog);
    case "declassify":
      return false;
    case "map":
      return isTainted(e.list, names, prog) || isTainted(e.body, names, prog);
    case "some":
    case "is":
      return isTainted(e.k === "some" ? e.value : e.a, names, prog);
    default:
      return false;
  }
}

export function personalField(prog: Program, name: string): boolean {
  for (const record of prog.records.values()) if (record.fields.some((field) => field.name === name && field.personal)) return true;
  return false;
}

function stmtsHave(stmts: Stmt[], pred: (stmt: Stmt) => boolean): boolean {
  for (const stmt of stmts) {
    if (pred(stmt)) return true;
    if (stmt.k === "if" && (stmtsHave(stmt.then, pred) || stmtsHave(stmt.else, pred))) return true;
  }
  return false;
}

export function personalLocks(prog: Program, effect: Item & { k: "effect" }): QueueNeed[] {
  const needs: QueueNeed[] = [];
  const add = (param: string) => needs.push({ level: 1, key: `1:${param}`, name: param, mode: "exclusive", param });
  for (const param of effect.params) if (param.personal) add(param.personal);
  const walk = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "forget" && stmt.subject.k === "name") add(stmt.subject.n);
      if (stmt.k === "write") {
        const index = stmt.path.steps.find((step) => step.k === "index");
        const fieldStep = stmt.path.steps.find((step) => step.k === "field");
        const literal = stmt.expr.k === "record" ? prog.records.get(stmt.expr.name) : undefined;
        const marked = (fieldStep?.k === "field" && personalField(prog, fieldStep.name)) || literal?.fields.some((field) => field.personal);
        if (marked && index?.k === "index" && index.i.k === "name") add(index.i.n);
      }
      if (stmt.k === "if") {
        walk(stmt.then);
        walk(stmt.else);
      }
    }
  };
  walk(effect.body);
  return needs;
}
