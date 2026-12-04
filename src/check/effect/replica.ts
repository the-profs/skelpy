import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Stmt } from "../../syntax/parser.ts";
import type { Program } from "../program.ts";
import { childExprs, idents } from "../walk.ts";

export function checkReplica(effect: Item & { k: "effect" }, prog: Program) {
  const writes = new Set<string>();
  const collect = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "write" && stmt.path.steps.length === 0 && prog.shared.has(stmt.path.root) && !prog.shared.get(stmt.path.root)?.replicaOf) {
        writes.add(stmt.path.root);
      }
      if (stmt.k === "if") {
        collect(stmt.then);
        collect(stmt.else);
      }
      if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") collect(stmt.body);
    }
  };
  collect(effect.body);
  const visit = (stmts: Stmt[], alias: Map<string, string>) => {
    for (const stmt of stmts) {
      if (stmt.k === "let") {
        scanCompare(stmt.expr, prog, stmt.span, alias);
        for (const name of idents(stmt.expr)) {
          const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
          if (of) alias.set(stmt.name, of);
        }
      }
      if (stmt.k === "allow" || stmt.k === "expect") scanReplica(stmt.expr, writes, prog, stmt.span, alias);
      if (stmt.k === "write") {
        const target = stmt.path.steps.length === 0 ? stmt.path.root : undefined;
        for (const name of idents(stmt.expr)) {
          const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
          if (!of) continue;
          const into = target ? prog.shared.get(target)?.replicaOf : undefined;
          if (into === of) continue;
          fail(stmt.span, `${name} is a replica of ${of}`);
        }
        scanReplica(stmt.expr, writes, prog, stmt.span, alias);
      }
      if (stmt.k === "after") {
        const args = [...stmt.args, ...(stmt.compensate?.args ?? [])];
        for (const arg of args) {
          for (const name of idents(arg)) {
            const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
            if (of) fail(stmt.span, `${name} is a replica of ${of}`);
          }
        }
      }
      if (stmt.k === "if") {
        scanReplica(stmt.cond, writes, prog, stmt.span, alias);
        visit(stmt.then, new Map(alias));
        visit(stmt.else, new Map(alias));
      }
      if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") visit(stmt.body, alias);
    }
  };
  visit(effect.body, new Map());
}

function rejectCompare(expr: SExpr, prog: Program, span: Span, alias: Map<string, string>) {
  if (expr.k !== "binop" || (expr.op !== "==" && expr.op !== "!=")) return;
  const left = idents(expr.a);
  const right = idents(expr.b);
  for (const name of left) {
    const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
    if (of && right.has(of)) fail(span, `${name} is a replica of ${of}`);
  }
  for (const name of right) {
    const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
    if (of && left.has(of)) fail(span, `${name} is a replica of ${of}`);
  }
}

function scanCompare(expr: SExpr, prog: Program, span: Span, alias: Map<string, string>) {
  rejectCompare(expr, prog, span, alias);
  for (const child of childExprs(expr)) scanCompare(child, prog, span, alias);
}

function scanReplica(expr: SExpr, writes: Set<string>, prog: Program, span: Span, alias: Map<string, string>) {
  rejectCompare(expr, prog, span, alias);
  for (const name of idents(expr)) {
    const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
    if (of && writes.has(of)) fail(span, `${name} is a replica of ${of}`);
  }
  for (const child of childExprs(expr)) scanReplica(child, writes, prog, span, alias);
}
