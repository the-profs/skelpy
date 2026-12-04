import type { Span } from "../errors.ts";
import type { SExpr } from "../expr.ts";
import type { Item } from "../parser.ts";
import type { Ui } from "../ui.ts";
import { personalLocks } from "./personal.ts";
import type { Program, QueueNeed } from "./program.ts";
import { walkExpr, walkUi } from "./walk.ts";

type Origin = "param" | "fresh" | "other";

export function reachablePures(prog: Program, screen: Item & { k: "screen" }): string[] {
  const names = new Set<string>();
  const consider = (name: string) => {
    if (names.has(name) || prog.pureKind.get(name) === "server") return;
    const pure = prog.pures.get(name);
    if (!pure) return;
    names.add(name);
    walkExpr(pure.body, (e) => {
      if ((e.k === "preview" || e.k === "call") && prog.pures.has(e.name)) consider(e.name);
      if (e.k === "name" && prog.pures.has(e.n)) consider(e.n);
    });
  };
  walkUi(screen.ui, (e) => {
    if ((e.k === "preview" || e.k === "call") && prog.pures.has(e.name)) consider(e.name);
    if (e.k === "name" && prog.pures.has(e.n)) consider(e.n);
  });
  const visit = (ui: Ui[]) => {
    for (const node of ui) {
      if (node.k === "input" && node.check) consider(node.check);
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") visit(node.children);
      if (node.k === "if") {
        visit(node.then);
        visit(node.else);
      }
      if (node.k === "for") visit(node.children);
    }
  };
  visit(screen.ui);
  return [...names];
}

export function effectNeeds(prog: Program, name: string): QueueNeed[] {
  const effect = prog.effects.get(name);
  if (!effect) return [];
  return [...analyzeEffect(prog, effect).needs, ...personalLocks(prog, effect)];
}

export function showIdentity(key: string): string {
  const cut = key.indexOf("\0");
  const collection = key.slice(0, cut);
  const who = key.slice(cut + 1);
  const name = who.startsWith("param:") || who.startsWith("fresh:") ? who.slice(who.indexOf(":") + 1) : who;
  return `${collection}[${name}]`;
}

function rowIdentity(expr: SExpr, origin: Map<string, Origin>): string | null {
  if (expr.k !== "name") return null;
  if (expr.n === "caller") return "caller";
  const kind = origin.get(expr.n);
  if (kind === "param" || kind === "fresh") return `${kind}:${expr.n}`;
  return null;
}

export function analyzeEffect(prog: Program, effect: Item & { k: "effect" }): { needs: QueueNeed[]; missing: { name: string; span: Span }[]; identities: Set<string> } {
  const params = new Set(effect.params.map((p) => p.name));
  const locked = new Set(effect.locks);
  const scalars = new Set<string>();
  const rows = new Map<string, string>();
  const identities = new Set<string>();
  const missing: { name: string; span: Span }[] = [];
  const seenMissing = new Set<string>();

  const noteRow = (collection: string, index: SExpr, origin: Map<string, Origin>) => {
    const who = rowIdentity(index, origin);
    if (who) identities.add(`${collection}\0${who}`);
  };

  const demand = (name: string, span: Span) => {
    if (locked.has(name) || seenMissing.has(name)) return;
    seenMissing.add(name);
    missing.push({ name, span });
  };

  const walkExpr = (e: SExpr, origin: Map<string, Origin>, asIndexBase: boolean) => {
    if (e.k === "name" && !asIndexBase && isCollection(prog, e.n)) demand(e.n, e.span);
    if (e.k === "name" && !asIndexBase && prog.shared.has(e.n) && !isCollection(prog, e.n)) scalars.add(e.n);
    if (e.k === "index" && e.a.k === "name" && prog.shared.has(e.a.n)) {
      const kind = originOf(e.i, origin);
      const indexed = indexParam(e.i, origin);
      noteRow(e.a.n, e.i, origin);
      if (indexed && !locked.has(e.a.n)) rows.set(`${e.a.n}:${indexed}`, indexed);
      else if (kind !== "fresh") demand(e.a.n, e.span);
      walkExpr(e.a, origin, true);
      walkExpr(e.i, origin, false);
      return;
    }
    if (e.k === "unop") walkExpr(e.a, origin, false);
    if (e.k === "binop") {
      walkExpr(e.a, origin, false);
      walkExpr(e.b, origin, false);
    }
    if (e.k === "field") walkExpr(e.a, origin, false);
    if (e.k === "list") for (const x of e.xs) walkExpr(x, origin, false);
    if (e.k === "call" || e.k === "preview") for (const a of e.args) walkExpr(a, origin, false);
    if (e.k === "method") {
      walkExpr(e.recv, origin, false);
      for (const a of e.args) walkExpr(a, origin, false);
    }
    if (e.k === "fold") {
      walkExpr(e.list, origin, false);
      walkExpr(e.init, origin, false);
      walkExpr(e.body, origin, false);
    }
    if (e.k === "map") {
      walkExpr(e.list, origin, false);
      walkExpr(e.body, origin, false);
    }
    if (e.k === "is") walkExpr(e.a, origin, false);
    if (e.k === "some") walkExpr(e.value, origin, false);
    if (e.k === "list") for (const x of e.xs) walkExpr(x, origin, false);
  };

  const walkStmt = (stmt: Stmt, origin: Map<string, Origin>) => {
    if (stmt.k === "write") {
      const index = stmt.path.steps.find((s) => s.k === "index");
      if (!index && isCollection(prog, stmt.path.root)) demand(stmt.path.root, stmt.span);
      if (!index && prog.shared.has(stmt.path.root) && !isCollection(prog, stmt.path.root)) scalars.add(stmt.path.root);
      if (index && index.k === "index" && prog.shared.has(stmt.path.root)) {
        const kind = originOf(index.i, origin);
        const indexed = indexParam(index.i, origin);
        noteRow(stmt.path.root, index.i, origin);
        if (indexed && !locked.has(stmt.path.root)) rows.set(`${stmt.path.root}:${indexed}`, indexed);
        else if (kind !== "fresh") demand(stmt.path.root, stmt.span);
        walkExpr(index.i, origin, false);
      }
      walkExpr(stmt.expr, origin, false);
    }
    if (stmt.k === "allow" || stmt.k === "expect") walkExpr(stmt.expr, origin, false);
    if (stmt.k === "let") {
      walkExpr(stmt.expr, origin, false);
      if (originOf(stmt.expr, origin) === "fresh") origin.set(stmt.name, "fresh");
    }
    if (stmt.k === "if") {
      walkExpr(stmt.cond, origin, false);
      for (const s of stmt.then) walkStmt(s, new Map(origin));
      for (const s of stmt.else) walkStmt(s, new Map(origin));
    }
    if (stmt.k === "drop") {
      const index = stmt.path.steps.find((step) => step.k === "index");
      if (index?.k === "index" && prog.shared.has(stmt.path.root)) {
        const indexed = indexParam(index.i, origin);
        noteRow(stmt.path.root, index.i, origin);
        if (indexed && !locked.has(stmt.path.root)) rows.set(`${stmt.path.root}:${indexed}`, indexed);
        else if (originOf(index.i, origin) !== "fresh") demand(stmt.path.root, stmt.span);
      }
    }
    if (stmt.k === "after") {
      for (const arg of stmt.args) walkExpr(arg, origin, false);
      if (stmt.key) walkExpr(stmt.key, origin, false);
      if (stmt.compensate) for (const arg of stmt.compensate.args) walkExpr(arg, origin, false);
    }
    if (stmt.k === "at" || stmt.k === "gateCall") for (const s of stmt.body) walkStmt(s, origin);
    if (stmt.k === "queueFull") for (const s of stmt.body) walkStmt(s, origin);
  };

  const origin = new Map<string, Origin>();
  for (const name of params) origin.set(name, "param");
  for (const stmt of effect.body) walkStmt(stmt, origin);

  const needs: QueueNeed[] = [];
  for (const name of scalars) needs.push({ level: 0, key: `0:${name}`, name, mode: "exclusive" });
  for (const name of effect.locks) needs.push({ level: 2, key: `2:${name}`, name, mode: "exclusive" });
  for (const [key, param] of rows) {
    const collection = key.slice(0, key.lastIndexOf(":"));
    needs.push({ level: 3, key: `3:${collection}:${param}`, name: collection, mode: "intent", param });
  }
  return { needs, missing, identities };
}

function originOf(e: SExpr, origin: Map<string, Origin>): Origin {
  if (e.k === "method" && e.recv.k === "name" && e.recv.n === "Id" && e.name === "new") return "fresh";
  if (e.k === "name" && origin.get(e.n) === "param") return "param";
  if (e.k === "name" && origin.get(e.n) === "fresh") return "fresh";
  return "other";
}

function indexParam(e: SExpr, origin: Map<string, Origin>): string | null {
  if (e.k === "name" && (origin.get(e.n) === "param" || e.n === "caller")) return e.n;
  return null;
}

function isCollection(prog: Program, name: string): boolean {
  return prog.shared.get(name)?.init.k === "list";
}
