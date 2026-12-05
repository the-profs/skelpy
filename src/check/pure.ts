import { fail } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Item } from "../syntax/parser.ts";
import { childExprs, idents, walkExpr } from "./walk.ts";
import type { Program, PureKind } from "./program.ts";
import { rejectIdNew } from "./expr.ts";

export function checkPure(prog: Program, pure: Item & { k: "pure" }) {
  if (writesShared(pure.body)) fail(pure.span, "a pure cannot write shared state");
  walkExpr(pure.body, (e) => rejectIdNew(e));
  const names = idents(pure.body);
  if ([...prog.screens.values()].some((s) => s.presence.some((p) => p.k === "presence" && names.has(p.name)))) {
    fail(pure.span, "a pure cannot read presence");
  }
  prog.pureKind.set(pure.name, classify(pure.body, prog));
}

export function propagateServerPures(prog: Program) {
  for (let hop = 0; hop < prog.pures.size; hop++) {
    for (const pure of prog.pures.values()) {
      if (callsServerPure(pure.body, prog)) prog.pureKind.set(pure.name, "server");
    }
  }
}

function writesShared(_expr: SExpr): boolean {
  return false;
}

function callsServerPure(expr: SExpr, prog: Program): boolean {
  if ((expr.k === "call" || expr.k === "preview") && prog.pureKind.get(expr.name) === "server") return true;
  return childExprs(expr).some((child) => callsServerPure(child, prog));
}

function classify(expr: SExpr, prog: Program): PureKind {
  const names = idents(expr);
  let view = false;
  for (const name of names) if (prog.shared.has(name)) view = true;
  if (readsHidden(expr, prog)) return "server";
  if (view) return "view";
  return "closed";
}

function readsHidden(expr: SExpr, prog: Program): boolean {
  const hidden = new Set<string>();
  for (const view of prog.views.values()) {
    const rec = prog.records.get(view.of);
    if (!rec) continue;
    for (const field of rec.fields) if (!view.fields.includes(field.name)) hidden.add(field.name);
  }
  let bad = false;
  walkExpr(expr, (e) => {
    if (e.k === "field" && hidden.has(e.name)) bad = true;
  });
  return bad;
}

// A pure that depends on its arguments alone, and calls no pure that does not. An effect may call
// one, because it reads nothing that the effect has to lock.
export function pureIsClosed(prog: Program, name: string, seen = new Set<string>()): boolean {
  const pure = prog.pures.get(name);
  if (!pure || seen.has(name)) return !!pure;
  if (prog.pureKind.get(name) !== "closed") return false;
  seen.add(name);
  let closed = true;
  walkExpr(pure.body, (e) => {
    if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name) && !pureIsClosed(prog, e.name, seen)) closed = false;
  });
  return closed;
}

// Every shared name a pure reads, through the pures it calls. An effect that calls the pure reads them
// too, so it has to lock them like any other read.
export function pureReads(prog: Program, name: string, seen = new Set<string>()): Set<string> {
  const reads = new Set<string>();
  const pure = prog.pures.get(name);
  if (!pure || seen.has(name)) return reads;
  seen.add(name);
  for (const ident of idents(pure.body)) if (prog.shared.has(ident)) reads.add(ident);
  walkExpr(pure.body, (e) => {
    if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name)) {
      for (const inner of pureReads(prog, e.name, seen)) reads.add(inner);
    }
  });
  return reads;
}
