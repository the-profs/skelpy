import type { Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Stmt } from "../../syntax/parser.ts";
import { personalLocks } from "../personal.ts";
import type { Program, QueueNeed } from "../program.ts";
import { pureReads } from "../pure.ts";
import { childExprs, innerBlocks, mapStmtExprs, walkExpr, walkUi } from "../walk.ts";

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
  return [...names];
}

// What an effect holds while it runs, found once for each effect of a program: a call asks for it each time, and the
// effect does not change while the program runs.
const needsOf = new WeakMap<Item, QueueNeed[]>();

export function effectNeeds(prog: Program, name: string): QueueNeed[] {
  const effect = prog.effects.get(name);
  if (!effect) return [];
  let needs = needsOf.get(effect);
  if (!needs) {
    needs = [...analyzeEffect(prog, effect).needs, ...personalLocks(prog, effect)];
    needsOf.set(effect, needs);
  }
  return needs;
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
): { needs: QueueNeed[]; missing: { name: string; span: Span }[]; identities: Set<string>; whole: Set<string> } {
  if (stack.has(effect.name)) return { needs: [], missing: [], identities: new Set(), whole: new Set() };
  const here = new Set(stack);
  here.add(effect.name);
  const params = new Set(effect.params.map((p) => p.name));
  const locked = new Set(effect.locks);
  const scalars = new Set<string>();
  const rows = new Map<string, string>();
  const identities = new Set<string>();
  // What the effect and the effects it calls touch whole, the scalars and the collections they lock: where its domain
  // is placed follows from them and from its rows (check/place.ts).
  const whole = new Set<string>(effect.locks);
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
    for (const name of found.whole) whole.add(name);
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

  // A statement's own rows first, a write's or a drop's; then each expression it holds (`mapStmtExprs`), what a
  // `let` binds, and the blocks it holds: each branch of an `if` with its own names, the other blocks with the body's.
  const walkStmt = (stmt: Stmt, origin: Map<string, Origin>) => {
    if (stmt.k === "write" || stmt.k === "drop") {
      const index = stmt.path.steps.find((step) => step.k === "index");
      const root = stmt.path.root;
      if (!index && stmt.k === "write" && isCollection(prog, root)) demand(root, stmt.span);
      if (!index && stmt.k === "write" && prog.shared.has(root) && !isCollection(prog, root)) scalars.add(root);
      if (index?.k === "index" && prog.shared.has(root)) {
        const indexed = indexParam(index.i, origin);
        noteRow(root, index.i, origin);
        if (indexed && !locked.has(root)) rows.set(`${root}:${indexed}`, indexed);
        else if (originOf(index.i, origin) !== "fresh") demand(root, stmt.span);
      }
    }
    mapStmtExprs(stmt, (e) => {
      walkExpr(e, origin, false);
      return e;
    });
    if (stmt.k === "let" && originOf(stmt.expr, origin) === "fresh") origin.set(stmt.name, "fresh");
    if (stmt.k === "call") absorb(stmt.name, stmt.args, origin);
    for (const block of innerBlocks(stmt)) {
      const names = stmt.k === "if" ? new Map(origin) : origin;
      for (const s of block) walkStmt(s, names);
    }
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
  for (const name of scalars) whole.add(name);
  return { needs, missing, identities, whole };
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
