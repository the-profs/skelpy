import { fail } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Read, Stmt } from "../../syntax/parser.ts";
import { showExpr } from "../../syntax/show.ts";
import type { Program } from "../program.ts";
import { pureReads } from "../pure.ts";
import { childExprs, eachStmt, innerBlocks, innerUis, mapStmtExprs, mapUiExprs, walkStmts } from "../walk.ts";
import type { Ui } from "../../syntax/ui.ts";

// A replica is a copy of a shared value that may be old: `replica listed of price`. It is read, shown, written into
// a row, and sent on like any value, and that it may be old is what it says. What it is never is mixed with the
// value it copies: compared with it, combined with it, or written back into it, since that would treat the old
// value as the current one. This follows each value to where it came from, through `let`, through the pures that
// read either, in effects, pures, and screens, and refuses an operator whose two sides are a replica and its source.

// `fields` is what a field of a row of a flow comes from, where it is not what the row comes from: a field its view
// reads from a replica.
type From = { replicas: Set<string>; sources: Set<string>; fields?: Map<string, From> };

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
  for (const screen of prog.screens.values()) screenUi(ctx, screen.ui, new Map());
}

// A row of a flow comes from the flow's collection, and a field its view reads from a replica from that replica.
function screenUi(ctx: Ctx, ui: Ui[], alias: Map<string, From>) {
  for (const node of ui) {
    mapUiExprs(node, (e) => {
      expr(ctx, e, alias);
      return e;
    });
    const flow = node.k === "for" ? ctx.prog.flows.get(node.flow) : undefined;
    const inner = node.k === "for" && flow ? new Map(alias).set(node.item, rowFrom(ctx, flow)) : alias;
    for (const block of innerUis(node)) screenUi(ctx, block, inner);
  }
}

function rowFrom(ctx: Ctx, flow: Item & { k: "flow" }): From {
  const row = origin(ctx, flow.collection);
  row.fields = new Map((ctx.prog.views.get(flow.view)?.lookups ?? []).map((lookup) => [lookup.name, origin(ctx, lookup.replica)]));
  return row;
}

function origin(ctx: Ctx, name: string): From {
  const out: From = { replicas: new Set(), sources: new Set() };
  const of = ctx.prog.shared.get(name)?.replicaOf;
  if (of) out.replicas.add(of);
  if (ctx.sources.has(name)) out.sources.add(name);
  return out;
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
  const merge = (known: From) => {
    for (const r of known.replicas) out.replicas.add(r);
    for (const s of known.sources) out.sources.add(s);
  };
  const visit = (node: SExpr) => {
    const own = node.k === "field" && node.a.k === "name" ? alias.get(node.a.n)?.fields?.get(node.name) : undefined;
    if (own) return merge(own);
    // An aggregate of a flow's rows on a screen comes from what its rows, and the fields it reads, come from.
    const flow = node.k === "map" && node.list.k === "name" && !alias.has(node.list.n) ? ctx.prog.flows.get(node.list.n) : undefined;
    if (node.k === "map" && flow) {
      const rows = new Map(alias).set(node.item, rowFrom(ctx, flow));
      merge(from(ctx, node.body, rows));
      if (node.where) merge(from(ctx, node.where, rows));
      return;
    }
    if (node.k === "name") merge(alias.get(node.n) ?? origin(ctx, node.n));
    if ((node.k === "call" || node.k === "preview") && ctx.prog.pures.has(node.name)) for (const read of pureReads(ctx.prog, node.name)) merge(origin(ctx, read));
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
    mapStmtExprs(stmt, (e) => {
      expr(ctx, e, alias);
      return e;
    });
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
    // Each branch of an `if` names its own copies; the other blocks name the body's.
    for (const block of innerBlocks(stmt)) stmts(ctx, block, stmt.k === "if" ? new Map(alias) : alias);
  }
}


// `reads catalog[product]`: an effect says what it reads of a replica, which may be old, and which row, so the map
// and the log say it, and a reader of the effect knows that what it read was a copy. A replica the effect writes
// itself is current to it, and is not said. What a pure it calls reads of one is read whole.
export function checkReads(prog: Program, effect: Item & { k: "effect" }) {
  const replica = (name: string) => !!prog.shared.get(name)?.replicaOf;
  for (const read of effect.reads) {
    const shared = prog.shared.get(read.name);
    if (!shared) fail(read.span, `unknown shared ${read.name}`);
    if (!shared.replicaOf) fail(read.span, `${read.name} is not a replica: an effect reads it as it is now`, `read a copy that may be old, replica copy of ${read.name}, or read ${read.name} itself without reads`);
    const key = read.key;
    if (key && !(key.k === "name" && (key.n === "caller" || effect.params.some((param) => param.name === key.n)))) {
      fail(key.span, `reads ${read.name}[...] names its row by caller or a parameter, known before the effect runs`);
    }
  }
  const written = new Set<string>();
  eachStmt(effect.body, (stmt) => {
    if (stmt.k === "write" || stmt.k === "drop") written.add(stmt.path.root);
  });
  // What the body reads of each replica: a row, by the text of its key, or all of it.
  const rows: { name: string; key: string; at: SExpr }[] = [];
  const whole: { name: string; at: SExpr }[] = [];
  const keyed = new Set<SExpr>();
  walkStmts(effect.body, (e) => {
    if (e.k === "index" && e.a.k === "name" && replica(e.a.n) && !written.has(e.a.n)) {
      rows.push({ name: e.a.n, key: showExpr(e.i), at: e });
      keyed.add(e.a);
    } else if (e.k === "name" && replica(e.n) && !written.has(e.n) && !keyed.has(e)) whole.push({ name: e.n, at: e });
    if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name)) {
      for (const name of pureReads(prog, e.name)) if (replica(name) && !written.has(name)) whole.push({ name, at: e });
    }
  });
  const used = new Set<Read>();
  const said = (name: string, key: string | null): Read | undefined =>
    effect.reads.find((read) => read.name === name && !read.key) ?? (key === null ? undefined : effect.reads.find((read) => read.name === name && read.key && showExpr(read.key) === key));
  for (const row of rows) {
    const read = said(row.name, row.key);
    if (!read) fail(row.at.span, `effect ${effect.name} reads ${row.name}[${row.key}], a copy that may be old, and does not say it`, `effect ${effect.name}(...) reads ${row.name}[${row.key}]`);
    used.add(read);
  }
  for (const item of whole) {
    const read = said(item.name, null);
    if (!read) fail(item.at.span, `effect ${effect.name} reads ${item.name}, a copy that may be old, and does not say it`, `effect ${effect.name}(...) reads ${item.name}`);
    used.add(read);
  }
  for (const read of effect.reads) {
    if (!used.has(read)) fail(read.span, `effect ${effect.name} says it reads ${read.name}${read.key ? `[${showExpr(read.key)}]` : ""}, and does not read it`, "take the reads away");
  }
}

// The record of a replica's rows, as the replica or what it copies says it: `shared products: List[Product]`.
export function replicaRecord(prog: Program, name: string): string | undefined {
  const replica = prog.shared.get(name);
  const said = replica?.type ?? (replica?.replicaOf ? prog.shared.get(replica.replicaOf)?.type : undefined);
  return said?.name === "List" && said.arg && prog.records.has(said.arg.name) ? said.arg.name : undefined;
}

// `title = catalog[course].title` in a view: a window is sent the field of a row of a replica, a copy that may be
// old, beside the row it sees. The row is found by a field the view shows, so the window learns nothing of what
// it hides, and what is sent is what every window may see of the replica's row: a field that a view of its record
// shows to anyone. Which rows a window gets, and their order, never depend on an old copy, so a flow neither
// filters nor sorts by such a field.
export function checkLookups(prog: Program, view: Item & { k: "view" }) {
  const record = prog.records.get(view.of);
  if (!record) return;
  for (const lookup of view.lookups) {
    const shared = prog.shared.get(lookup.replica);
    if (!shared) fail(lookup.span, `unknown shared ${lookup.replica}`);
    if (!shared.replicaOf) fail(lookup.span, `${lookup.replica} is not a replica: a view reads a row of a copy that may be old`, `replica copy of ${lookup.replica}, written by the effects that keep it`);
    if (record.fields.some((field) => field.name === lookup.name)) fail(lookup.span, `${lookup.name} is a field of ${record.name}, and a field read from a replica takes another name`);
    const key = record.fields.find((field) => field.name === lookup.key);
    if (!key) fail(lookup.span, `${lookup.key} is not a field of ${record.name}`);
    if (!view.fields.includes(lookup.key)) fail(lookup.span, `${lookup.key} is not in view ${view.name}, and a row of ${lookup.replica} is found by a field the view shows`, `show ${lookup.key} in ${view.name}`);
    if (key.personal) fail(lookup.span, `${lookup.key} is personal, and the row read by it would tell every window something of it`);
    if (key.type.name !== "Id") fail(lookup.span, `${lookup.replica} is read by the id of a row, an Id, and ${lookup.key} is ${key.type.name}`);
    const rows = replicaRecord(prog, lookup.replica);
    if (!rows) fail(lookup.span, `${lookup.replica} does not say what its rows are`, `shared ${shared.replicaOf}: List[Row] = []`);
    const found = prog.records.get(rows)!.fields.find((field) => field.name === lookup.field);
    if (!found) fail(lookup.span, `${lookup.field} is not a field of ${rows}`);
    const open = [...prog.views.values()].some((other) => other.of === rows && other.fields.includes(lookup.field) && other.allow?.k === "name" && other.allow.n === "anyone");
    if (found.personal || !open) fail(lookup.span, `${lookup.field} of ${rows} is not shown to anyone, and ${view.name} would show it to whoever sees a row`, `show ${lookup.field} in a view of ${rows} that allows anyone`);
  }
}
