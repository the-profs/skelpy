import type { Program } from "../../check/program.ts";
import { freeNames } from "../../check/walk.ts";
import { rowDelta } from "../../value/delta.ts";
import { evalExpr, type Env } from "../../eval/eval.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { field, isTruthy, rec, reveal, show, NONE, type Value } from "../../value/value.ts";

export type FlowCache = {
  on: boolean;
  seq: bigint;
  windows: Map<string, { value: Value; start: number }>;
  applied: Map<string, number>;
  names: Map<string, string[]>;
  calls: Map<string, Map<string, SExpr[]>>;
  seen: Map<string, Value>;
};

export function createFlowCache(): FlowCache {
  return {
    on: false,
    seq: -1n,
    windows: new Map(),
    applied: new Map(),
    names: new Map(),
    calls: new Map(),
    seen: new Map(),
  };
}

export function flowCalls(ui: Ui[]): Map<string, SExpr[]> {
  const calls = new Map<string, SExpr[]>();
  const walk = (nodes: Ui[]) => {
    for (const node of nodes) {
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") walk(node.children);
      if (node.k === "if") {
        walk(node.then);
        walk(node.else);
      }
      if (node.k === "for" && node.flow) {
        calls.set(node.flow, node.args);
        walk(node.children);
      }
    }
  };
  walk(ui);
  return calls;
}

export function screenCalls(cache: FlowCache, screen: Item & { k: "screen" }): Map<string, SExpr[]> {
  const found = cache.calls.get(screen.name);
  if (found) return found;
  const calls = flowCalls(screen.ui);
  cache.calls.set(screen.name, calls);
  return calls;
}

export function flowNames(cache: FlowCache, flow: Item & { k: "flow" }): string[] {
  const found = cache.names.get(flow.name);
  if (found) return found;
  const names = flow.where ? [...new Set(freeNames(flow.where))] : [];
  cache.names.set(flow.name, names);
  return names;
}

export function rowFields(prog: Program, flow: Item & { k: "flow" }): Set<string> | null {
  if (!flow.view) return null;
  const view = prog.views.get(flow.view);
  const record = view ? prog.records.get(view.of) : undefined;
  if (!record) return null;
  return new Set(record.fields.map((item) => item.name));
}

export function cachedWindow(
  prog: Program,
  cache: FlowCache,
  logSeq: bigint,
  flow: Item & { k: "flow" },
  env: Env,
  offset: number,
  cap: number,
): Value {
  const cacheKey = cache.on ? windowKey(prog, cache, flow, env, offset) : null;
  if (cacheKey) {
    if (cache.seq !== logSeq) {
      cache.windows.clear();
      cache.seq = logSeq;
    }
    const hit = cache.windows.get(cacheKey);
    if (hit) {
      cache.applied.set(flow.name, hit.start);
      return hit.value;
    }
  }
  const value = computeWindow(prog, cache, flow, env, offset, cap);
  if (cacheKey) cache.windows.set(cacheKey, { value, start: cache.applied.get(flow.name) ?? offset });
  return value;
}

export function flowPatch(cache: FlowCache, session: string, name: string, next: Value): Value {
  const key = `${session}\0${name}`;
  const prev = cache.seen.get(key);
  cache.seen.set(key, next);
  if (!prev) return next;
  return rowDelta(prev, next);
}

function windowKey(prog: Program, cache: FlowCache, flow: Item & { k: "flow" }, env: Env, offset: number): string | null {
  const fields = rowFields(prog, flow);
  const parts = [flow.name, String(offset)];
  for (const param of flow.params) {
    const printed = finger(env.get(param.name));
    if (printed === null) return null;
    parts.push(param.name, printed);
  }
  for (const name of flowNames(cache, flow)) {
    if (flow.params.some((param) => param.name === name)) continue;
    if (name !== "caller" && fields?.has(name)) continue;
    if (!fields && name !== "caller") return null;
    const printed = finger(env.get(name));
    if (printed === null) return null;
    parts.push(name, printed);
  }
  return parts.join("\0");
}

// Below this many rows a pass over the list is cheaper than an index.
const INDEXED = 64;

// How a `where` that holds `field == something` finds its rows without reading the others. `probe` is
// what the field must equal and depends on the caller, the parameters and the shared state, never on the
// row, so it has one value for a window. The rows found are still tested against the whole `where`.
type Plan = { field: string; probe: SExpr };

const plans = new WeakMap<object, Plan | null>();

function conjuncts(expr: SExpr): SExpr[] {
  return expr.k === "binop" && expr.op === "and" ? [...conjuncts(expr.a), ...conjuncts(expr.b)] : [expr];
}

// A name stands for the row's field when the row has it, except `caller` and the parameters, which the
// row never shadows. So `field` is a name that is one of the record's fields and not one of those, and
// `probe` mentions no such name either.
function planFor(prog: Program, flow: Item & { k: "flow" }): Plan | null {
  if (plans.has(flow)) return plans.get(flow)!;
  const found = makePlan(prog, flow);
  plans.set(flow, found);
  return found;
}

function makePlan(prog: Program, flow: Item & { k: "flow" }): Plan | null {
  const fields = rowFields(prog, flow);
  if (!flow.where || !fields) return null;
  const free = (name: string) => name !== "caller" && !flow.params.some((p) => p.name === name);
  const ofRow = (name: string) => free(name) && fields.has(name);
  const parts = conjuncts(flow.where);
  for (const part of parts) {
    if (part.k !== "binop" || part.op !== "==") continue;
    for (const [left, right] of [[part.a, part.b], [part.b, part.a]] as const) {
      if (left.k !== "name" || !ofRow(left.n)) continue;
      if (freeNames(right).some(ofRow)) continue;
      return { field: left.n, probe: right };
    }
  }
  return null;
}

// What a field of the rows of one list holds, by value. A row whose field cannot be told apart by its
// fingerprint (a list, a record) or that does not have it is in `loose` and is always tested.
type Lookup = { found: Map<string, number[]>; loose: number[] };

const lookups = new WeakMap<readonly Value[], Map<string, Lookup>>();

function lookupOf(rows: readonly Value[], name: string): Lookup {
  let byField = lookups.get(rows);
  if (!byField) {
    byField = new Map();
    lookups.set(rows, byField);
  }
  let held = byField.get(name);
  if (held) return held;
  held = { found: new Map(), loose: [] };
  for (let at = 0; at < rows.length; at++) {
    const row = rows[at]!;
    const own = row.t === "rec" ? row.f.find(([key]) => key === name) : undefined;
    const print = own ? finger(reveal(own[1]) ?? NONE) : null;
    if (print === null) {
      held.loose.push(at);
      continue;
    }
    const bucket = held.found.get(print);
    if (bucket) bucket.push(at);
    else held.found.set(print, [at]);
  }
  byField.set(name, held);
  return held;
}

// The places in the list of the rows the window may hold, in the order of the list, or null when every row must be read.
function candidates(prog: Program, flow: Item & { k: "flow" }, rows: readonly Value[], env: Env): number[] | null {
  if (rows.length < INDEXED) return null;
  const plan = planFor(prog, flow);
  if (!plan) return null;
  let print: string | null;
  try {
    print = finger(evalExpr(plan.probe, env));
  } catch {
    return null;
  }
  if (print === null) return null;
  const held = lookupOf(rows, plan.field);
  const hit = held.found.get(print) ?? [];
  if (held.loose.length === 0) return hit;
  return [...hit, ...held.loose].sort((a, b) => a - b);
}

function computeWindow(prog: Program, cache: FlowCache, flow: Item & { k: "flow" }, env: Env, offset: number, cap: number): Value {
  const coll = env.get(flow.collection);
  const rows = coll?.t === "list" ? coll.xs : [];
  const where = flow.where;
  // One scope serves every row: a row sets its fields, and puts back what they shadowed after.
  const scope = new Map(env);
  const passes = (row: Value): boolean => {
    if (!where) return true;
    const set: string[] = [];
    if (row.t === "rec") {
      for (const [key, value] of row.f) {
        if (key === "caller" || flow.params.some((p) => p.name === key)) continue;
        scope.set(key, reveal(value) ?? NONE);
        set.push(key);
      }
    }
    try {
      return isTruthy(evalExpr(where, scope));
    } finally {
      for (const key of set) {
        const before = env.get(key);
        if (before) scope.set(key, before);
        else scope.delete(key);
      }
    }
  };
  const at = candidates(prog, flow, rows, env);
  let xs = at ? at.map((i) => rows[i]!).filter(passes) : rows.filter(passes);
  if (flow.sort) {
    const key = flow.sort;
    xs.sort((a, b) => compareValues(field(a, key), field(b, key)));
  }
  const take = Math.min(flow.limit, cap);
  const start = Math.min(Math.max(0, offset), Math.max(0, xs.length - take));
  cache.applied.set(flow.name, start);
  xs = xs.slice(start, start + take).map((row) => project(prog, flow.view, row));
  return { t: "list", xs };
}

function project(prog: Program, viewName: string | null, row: Value): Value {
  if (!viewName || row.t !== "rec") return row;
  const view = prog.views.get(viewName);
  if (!view) return row;
  const allowed = new Set(view.fields);
  return rec(Object.fromEntries(row.f.filter(([key]) => allowed.has(key)).map(([key, value]) => [key, reveal(value) ?? NONE])));
}

function compareValues(a: Value | undefined, b: Value | undefined): number {
  a = reveal(a);
  b = reveal(b);
  if (!a && !b) return 0;
  if (!a) return -1;
  if (!b) return 1;
  if (a.t === "int" && b.t === "int") return a.n < b.n ? -1 : a.n > b.n ? 1 : 0;
  if (a.t === "money" && b.t === "money" && a.cur === b.cur) return a.cents < b.cents ? -1 : a.cents > b.cents ? 1 : 0;
  return show(a).localeCompare(show(b));
}

function finger(value: Value | undefined): string | null {
  if (!value) return "missing";
  switch (value.t) {
    case "int":
      return `i:${value.n}`;
    case "text":
      return `t:${value.s}`;
    case "bool":
      return value.v ? "b:1" : "b:0";
    case "none":
      return "none";
    case "tag":
      return `tag:${value.name}`;
    case "money":
      return `m:${value.cents}:${value.cur}`;
    case "id":
      return `id:${[...value.b].join(".")}`;
    default:
      return null;
  }
}
