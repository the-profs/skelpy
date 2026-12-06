import type { Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Stmt } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { personalLocks } from "../personal.ts";
import type { Program, QueueNeed } from "../program.ts";
import { pureReads } from "../pure.ts";
import { childExprs, walkExpr, walkUi } from "../walk.ts";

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
  const name = who.startsWith("param:") || who.startsWith("fresh:") || who.startsWith("arg:") ? who.slice(who.lastIndexOf(":") + 1) : who;
  return `${collection}[${name}]`;
}

function rowIdentity(expr: SExpr, origin: Map<string, Origin>): string | null {
  if (expr.k !== "name") return null;
  if (expr.n === "caller") return "caller";
  const kind = origin.get(expr.n);
  if (kind === "param" || kind === "fresh") return `${kind}:${expr.n}`;
  return null;
}

export function analyzeEffect(
  prog: Program,
  effect: Item & { k: "effect" },
  subst = new Map<string, string>(),
  stack = new Set<string>(),
  top = effect.name,
): { needs: QueueNeed[]; missing: { name: string; span: Span }[]; identities: Set<string> } {
  if (stack.has(effect.name)) return { needs: [], missing: [], identities: new Set() };
  const here = new Set(stack);
  here.add(effect.name);
  const params = new Set(effect.params.map((p) => p.name));
  const locked = new Set(effect.locks);
  const scalars = new Set<string>();
  const rows = new Map<string, string>();
  const identities = new Set<string>();
  const missing: { name: string; span: Span }[] = [];
  const seenMissing = new Set<string>();

  const qualify = (who: string) => {
    if (who === "caller") return who;
    if (who.startsWith("param:")) return subst.get(who.slice("param:".length)) ?? who;
    if (who.startsWith("fresh:") && effect.name !== top) {
      const rest = who.slice("fresh:".length);
      return rest.startsWith(`${effect.name}:`) ? who : `fresh:${effect.name}:${rest}`;
    }
    return who;
  };

  const noteRow = (collection: string, index: SExpr, origin: Map<string, Origin>) => {
    const who = rowIdentity(index, origin);
    if (who) identities.add(`${collection}\0${qualify(who)}`);
  };

  const absorb = (name: string, args: SExpr[], origin: Map<string, Origin>) => {
    const callee = prog.effects.get(name);
    if (!callee || here.has(name)) return;
    const bound = new Map<string, string>();
    callee.params.forEach((param, i) => {
      const arg = args[i];
      const token = identityToken(arg, origin, subst);
      bound.set(param.name, token ? qualify(token) : `arg:${effect.name}:${param.name}:${arg?.span.line ?? 0}:${arg?.span.col ?? i}`);
    });
    const found = analyzeEffect(prog, callee, bound, here, top);
    for (const id of found.identities) identities.add(id);
  };

  const demand = (name: string, span: Span) => {
    if (locked.has(name) || seenMissing.has(name)) return;
    seenMissing.add(name);
    missing.push({ name, span });
  };

  // A replica is a copy that may be old. Reading it is not a second row and takes no lock: that it may be old
  // is what it says. What is refused is mixing it with the value it copies (replica.ts).
  const replica = (name: string) => !!prog.shared.get(name)?.replicaOf;
  const walkExpr = (e: SExpr, origin: Map<string, Origin>, asIndexBase: boolean) => {
    if (e.k === "call") absorb(e.name, e.args, origin);
    if (e.k === "name" && replica(e.n)) return;
    if (e.k === "index" && e.a.k === "name" && replica(e.a.n)) {
      walkExpr(e.i, origin, false);
      return;
    }
    if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name) && !prog.effects.has(e.name)) {
      for (const read of pureReads(prog, e.name)) {
        if (replica(read)) continue;
        if (isCollection(prog, read)) demand(read, e.span);
        else scalars.add(read);
      }
    }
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
    for (const child of childExprs(e)) walkExpr(child, origin, false);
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
      if (stmt.then) for (const arg of stmt.then.args) walkExpr(arg, origin, false);
      if (stmt.compensate) for (const arg of stmt.compensate.args) walkExpr(arg, origin, false);
    }
    if (stmt.k === "call" || stmt.k === "stop" || stmt.k === "tell") {
      for (const arg of stmt.args) walkExpr(arg, origin, false);
      if (stmt.k === "call") absorb(stmt.name, stmt.args, origin);
    }
    if (stmt.k === "assign" || stmt.k === "result") walkExpr(stmt.expr, origin, false);
    if (stmt.k === "forget") walkExpr(stmt.subject, origin, false);
    if (stmt.k === "at" || stmt.k === "gateCall") for (const s of stmt.body) walkStmt(s, origin);
    if (stmt.k === "queueFull") for (const s of stmt.body) walkStmt(s, origin);
  };

  const origin = new Map<string, Origin>();
  for (const name of params) origin.set(name, "param");
  for (const stmt of effect.body) walkStmt(stmt, origin);

  const needs: QueueNeed[] = [];
  for (const name of scalars) needs.push({ level: 0, key: `0:${name}`, name, mode: "exclusive" });
  for (const name of effect.locks) needs.push({ level: 2, key: `2:${name}`, name, mode: "exclusive" });
  // A row is held alone, and its collection with an intent: two calls on one row take turns, calls on other rows
  // of it run together, and `locks` of the collection, which is exclusive there, waits for all of them.
  const intents = new Set<string>();
  for (const [key, param] of rows) {
    const collection = key.slice(0, key.lastIndexOf(":"));
    if (!intents.has(collection) && !effect.locks.includes(collection)) {
      intents.add(collection);
      needs.push({ level: 2, key: `2:${collection}`, name: collection, mode: "intent" });
    }
    needs.push({ level: 3, key: `3:${collection}:${param}`, name: collection, mode: "exclusive", param });
  }
  return { needs, missing, identities };
}

function originOf(e: SExpr, origin: Map<string, Origin>): Origin {
  if (e.k === "method" && e.recv.k === "name" && e.recv.n === "Id" && e.name === "new") return "fresh";
  if (e.k === "name" && origin.get(e.n) === "param") return "param";
  if (e.k === "name" && origin.get(e.n) === "fresh") return "fresh";
  return "other";
}

function identityToken(expr: SExpr | undefined, origin: Map<string, Origin>, subst: Map<string, string>): string | null {
  if (!expr || expr.k !== "name") return null;
  if (expr.n === "caller") return "caller";
  const kind = origin.get(expr.n);
  if (kind === "param") return subst.get(expr.n) ?? `param:${expr.n}`;
  if (kind === "fresh") return `fresh:${expr.n}`;
  return null;
}

function indexParam(e: SExpr, origin: Map<string, Origin>): string | null {
  if (e.k === "name" && (origin.get(e.n) === "param" || e.n === "caller")) return e.n;
  return null;
}

function isCollection(prog: Program, name: string): boolean {
  return prog.shared.get(name)?.init.k === "list";
}
