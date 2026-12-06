import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Stmt } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import type { Program } from "../program.ts";
import { pureReads } from "../pure.ts";
import { childExprs, walkUi } from "../walk.ts";

// A replica is a copy of a shared value that may be old: `replica listed of price`. It is read, shown, written into
// a row, and sent on like any value, and that it may be old is what it says. What it is never is mixed with the
// value it copies: compared with it, combined with it, or written back into it, since that would treat the old
// value as the current one. This follows each value to where it came from, through `let`, through the pures that
// read either, in effects, pures, and screens, and refuses an operator whose two sides are a replica and its source.

type From = { replicas: Set<string>; sources: Set<string> };

export function checkReplicas(prog: Program) {
  const sources = new Set<string>();
  for (const shared of prog.shared.values()) if (shared.replicaOf) sources.add(shared.replicaOf);
  if (sources.size === 0) return;
  const ctx: Ctx = { prog, sources, params: new Map() };
  for (const pure of prog.pures.values()) expr(ctx, pure.body, new Map());
  // What an effect is given by `after`, `stop`, or a call comes from where its caller took it, so a copy passed
  // to an effect that writes it into the value it copies is found there too. This is repeated until it settles.
  for (let round = 0; round < prog.effects.size + 1; round++) {
    const before = JSON.stringify([...ctx.params].map(([k, v]) => [k, [...v.replicas], [...v.sources]]));
    for (const effect of prog.effects.values()) {
      ctx.checking = false;
      stmts(ctx, effect.body, paramAlias(ctx, effect));
    }
    if (JSON.stringify([...ctx.params].map(([k, v]) => [k, [...v.replicas], [...v.sources]])) === before) break;
  }
  ctx.checking = true;
  for (const effect of prog.effects.values()) stmts(ctx, effect.body, paramAlias(ctx, effect));
  for (const screen of prog.screens.values()) walkUi(screen.ui, (e) => mixed(ctx, e, new Map()));
}

// `params` is what each parameter of each effect may hold, by "effect\0param"; `checking` is false while that
// is being worked out, and nothing is refused then.
type Ctx = { prog: Program; sources: Set<string>; params: Map<string, From>; checking?: boolean };

function paramAlias(ctx: Ctx, effect: Item & { k: "effect" }): Map<string, From> {
  const alias = new Map<string, From>();
  for (const param of effect.params) {
    const known = ctx.params.get(`${effect.name}\0${param.name}`);
    if (known) alias.set(param.name, known);
  }
  return alias;
}

function pass(ctx: Ctx, effect: string, args: SExpr[], alias: Map<string, From>) {
  const callee = ctx.prog.effects.get(effect);
  if (!callee) return;
  const params = callee.params.filter((param) => !param.secret);
  args.forEach((arg, i) => {
    const param = params[i];
    if (!param) return;
    const key = `${effect}\0${param.name}`;
    const got = from(ctx, arg, alias);
    const known = ctx.params.get(key) ?? { replicas: new Set<string>(), sources: new Set<string>() };
    for (const r of got.replicas) known.replicas.add(r);
    for (const s of got.sources) known.sources.add(s);
    ctx.params.set(key, known);
  });
}

function from(ctx: Ctx, e: SExpr, alias: Map<string, From>): From {
  const out: From = { replicas: new Set(), sources: new Set() };
  const add = (name: string) => {
    const of = ctx.prog.shared.get(name)?.replicaOf;
    if (of) out.replicas.add(of);
    if (ctx.sources.has(name)) out.sources.add(name);
  };
  const visit = (node: SExpr) => {
    if (node.k === "name") {
      const known = alias.get(node.n);
      if (known) {
        for (const r of known.replicas) out.replicas.add(r);
        for (const s of known.sources) out.sources.add(s);
      } else add(node.n);
    }
    if ((node.k === "call" || node.k === "preview") && ctx.prog.pures.has(node.name)) for (const read of pureReads(ctx.prog, node.name)) add(read);
    for (const child of childExprs(node)) visit(child);
  };
  visit(e);
  return out;
}

function mixed(ctx: Ctx, e: SExpr, alias: Map<string, From>) {
  if (ctx.checking === false) return;
  if (e.k !== "binop" || e.op === "and" || e.op === "or") return;
  const a = from(ctx, e.a, alias);
  const b = from(ctx, e.b, alias);
  for (const [one, other] of [[a, b], [b, a]] as const) {
    for (const source of one.replicas) {
      if (other.sources.has(source)) {
        const copy = [...ctx.prog.shared.values()].find((item) => item.replicaOf === source)?.name ?? "a replica";
        fail(e.span, `${copy} is a replica of ${source}, and it is not ${["==", "!=", "<", ">", "<=", ">="].includes(e.op) ? "compared" : "combined"} with it`, "a replica may be old; read the current value, or keep to the copy");
      }
    }
  }
}

function expr(ctx: Ctx, e: SExpr, alias: Map<string, From>) {
  mixed(ctx, e, alias);
  for (const child of childExprs(e)) expr(ctx, child, alias);
}

function stmts(ctx: Ctx, body: Stmt[], alias: Map<string, From>) {
  for (const stmt of body) {
    for (const e of exprsOf(stmt)) expr(ctx, e, alias);
    if (stmt.k === "let") alias.set(stmt.name, from(ctx, stmt.expr, alias));
    if (stmt.k === "write") {
      const into = stmt.path.root;
      const value = from(ctx, stmt.expr, alias);
      if (ctx.checking !== false && ctx.sources.has(into) && value.replicas.has(into)) {
        fail(stmt.span, `a replica of ${into} is not written into ${into}`, "a replica may be old; the current value is written from what is current");
      }
    }
    if (stmt.k === "after") {
      if (!stmt.exec) pass(ctx, stmt.name, stmt.args, alias);
      if (stmt.then) pass(ctx, stmt.then.name, stmt.then.args, alias);
      if (stmt.compensate) pass(ctx, stmt.compensate.name, stmt.compensate.args, alias);
    }
    if (stmt.k === "call" || stmt.k === "stop") pass(ctx, stmt.name, stmt.args, alias);
    if (stmt.k === "let" && stmt.expr.k === "call") pass(ctx, stmt.expr.name, stmt.expr.args, alias);
    if (stmt.k === "if") {
      stmts(ctx, stmt.then, new Map(alias));
      stmts(ctx, stmt.else, new Map(alias));
    }
    if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") stmts(ctx, stmt.body, alias);
  }
}

function exprsOf(stmt: Stmt): SExpr[] {
  switch (stmt.k) {
    case "let":
    case "allow":
    case "expect":
    case "result":
    case "assign":
      return [stmt.expr];
    case "write":
      return [stmt.expr, ...stmt.path.steps.flatMap((step) => (step.k === "index" ? [step.i] : []))];
    case "if":
      return [stmt.cond];
    case "after":
      return [...stmt.args, ...(stmt.key ? [stmt.key] : []), ...(stmt.then?.args ?? []), ...(stmt.compensate?.args ?? [])];
    case "call":
    case "tell":
    case "stop":
      return stmt.args;
    default:
      return [];
  }
}

