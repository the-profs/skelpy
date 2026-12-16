import type { Program, Total } from "../../check/program.ts";
import { conjuncts, eachUi, freeNames, walkExpr } from "../../check/walk.ts";
import type { Ui } from "../../syntax/ui.ts";
import { rowDelta } from "../../value/delta.ts";
import { evalExpr, type Env } from "../../eval/eval.ts";
import { keptTo, sameOrganisation } from "../tenant.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item } from "../../syntax/parser.ts";
import { fingerprint, rowAt, rowsStamp, rowsWith } from "../../value/rows.ts";
import { compareForSort } from "../../value/order.ts";
import { equal, field, isTruthy, rec, reveal, NONE, type Value } from "../../value/value.ts";

export type FlowCache = {
  on: boolean;
  seq: bigint;
  windows: Map<string, { value: Value; start: number }>;
  // Windows kept past a commit, by the same key, with what the rows they were found among were at (`rowsStamp`): a
  // commit to the rows of one organisation, or one person, leaves the windows of the others as they were.
  lasting: Map<string, { value: Value; start: number; stamp: string }>;
  applied: Map<string, number>;
  names: Map<string, string[]>;
  calls: Map<string, Map<string, SExpr[]>>;
  seen: Map<string, Value>;
  // The identities a row condition may compare with, `operator`, `clock`, and the gates. They are read on the
  // server only and are not put in what a window receives.
  identities: Env;
};

export function createFlowCache(): FlowCache {
  return {
    on: false,
    seq: -1n,
    windows: new Map(),
    lasting: new Map(),
    applied: new Map(),
    names: new Map(),
    calls: new Map(),
    seen: new Map(),
    identities: new Map(),
  };
}

export function flowCalls(ui: Ui[]): Map<string, SExpr[]> {
  const calls = new Map<string, SExpr[]>();
  eachUi(ui, (node) => {
    if (node.k === "for" && node.flow) calls.set(node.flow, node.args);
  });
  return calls;
}

export function screenCalls(cache: FlowCache, screen: Item & { k: "screen" }): Map<string, SExpr[]> {
  const found = cache.calls.get(screen.name);
  if (found) return found;
  const calls = flowCalls(screen.ui);
  cache.calls.set(screen.name, calls);
  return calls;
}

// What a row must meet to be in a window: the flow's `where`, and the `allow` of its view, which says who may
// see the row. They are one condition, so the plan, the cache, and the window all read the same thing. In a program
// with a tenant, a window reads the rows of its organisation only, or, on a screen outside any, `outside`, those
// runtime/tenant.ts says.
const conditions = [new WeakMap<object, SExpr | null>(), new WeakMap<object, SExpr | null>()];

export function rowCondition(prog: Program, flow: Item & { k: "flow" }, outside = false): SExpr | null {
  const kept = conditions[outside ? 1 : 0]!;
  if (kept.has(flow)) return kept.get(flow)!;
  const allow = prog.views.get(flow.view)?.allow ?? null;
  const open = !allow || (allow.k === "name" && allow.n === "anyone");
  const parts = [keptTo(prog, flow.collection, flow.span, outside), flow.where, open ? null : allow].filter((part): part is SExpr => part !== null);
  const found = parts.length ? parts.reduce((a, b) => ({ k: "binop" as const, op: "and", a, b, span: flow.span })) : null;
  kept.set(flow, found);
  return found;
}

// Whether a window's names are those of a screen outside any organisation: its `tenant` is none.
function outsideOf(prog: Program, env: Env): boolean {
  return !!prog.tenant && env.get("tenant")?.t === "none";
}

export function flowNames(prog: Program, cache: FlowCache, flow: Item & { k: "flow" }): string[] {
  const found = cache.names.get(flow.name);
  if (found) return found;
  const conditions = [rowCondition(prog, flow), rowCondition(prog, flow, true)].filter((one): one is SExpr => one !== null);
  const names = [...new Set(conditions.flatMap((one) => freeNames(one)))];
  cache.names.set(flow.name, names);
  return names;
}

export function rowFields(prog: Program, flow: Item & { k: "flow" }): Set<string> | null {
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
  offset: number | null,
  cap: number,
): Value {
  env = new Map([...env, ...cache.identities]);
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
    const stamp = windowStamp(prog, flow, env);
    const kept = stamp === null ? undefined : cache.lasting.get(cacheKey);
    if (kept && kept.stamp === stamp) {
      cache.windows.set(cacheKey, kept);
      cache.applied.set(flow.name, kept.start);
      return kept.value;
    }
  }
  const value = computeWindow(prog, cache, flow, env, offset, cap);
  if (cacheKey) {
    const found = { value, start: cache.applied.get(flow.name) ?? offset ?? 0 };
    cache.windows.set(cacheKey, found);
    const stamp = windowStamp(prog, flow, env);
    if (stamp !== null) {
      if (cache.lasting.size >= LASTING) cache.lasting.clear();
      cache.lasting.set(cacheKey, { ...found, stamp });
    }
  }
  return value;
}

export function flowPatch(cache: FlowCache, session: string, name: string, next: Value): Value {
  const key = `${session}\0${name}`;
  const prev = cache.seen.get(key);
  cache.seen.set(key, next);
  if (!prev) return next;
  return rowDelta(prev, next);
}

function windowKey(prog: Program, cache: FlowCache, flow: Item & { k: "flow" }, env: Env, offset: number | null): string | null {
  const fields = rowFields(prog, flow);
  const parts = [flow.name, String(offset)];
  for (const param of flow.params) {
    const printed = fingerprint(env.get(param.name));
    if (printed === null) return null;
    parts.push(param.name, printed);
  }
  for (const name of flowNames(prog, cache, flow)) {
    if (flow.params.some((param) => param.name === name)) continue;
    // The rows of a relation are the same for every window while the log stays where it is, and the stamp of a window
    // kept past a commit says what of them it read (`relationStamps`).
    if (relationRows(prog, flow).has(name)) continue;
    if (name !== "caller" && fields?.has(name)) continue;
    if (!fields && name !== "caller") return null;
    const printed = fingerprint(env.get(name));
    if (printed === null) return null;
    parts.push(name, printed);
  }
  return parts.join("\0");
}

// Below this many rows a pass over the list is cheaper than an index.
const INDEXED = 64;
// The windows kept past a commit, at most; past it they are found again.
const LASTING = 10000;

// What the rows a window is found among are at, when the flow finds them by a field equal to a value of the window
// and its view reads no copy and shows no field to a relation, which change apart: null when it cannot say, and the
// window is found again.
function windowStamp(prog: Program, flow: Item & { k: "flow" }, env: Env): string | null {
  const coll = env.get(flow.collection);
  const view = prog.views.get(flow.view);
  if (coll?.t !== "list" || coll.xs.length < INDEXED || view?.lookups.length || view?.owned.some((owned) => owned.relation)) return null;
  const plan = planFor(prog, flow, outsideOf(prog, env));
  if (!plan) return null;
  let print: string | null;
  try {
    print = fingerprint(evalExpr(plan.probe, env));
  } catch {
    return null;
  }
  const stamp = print === null ? null : rowsStamp(coll.xs, plan.field, print);
  const ties = relationStamps(prog, flow, env);
  return stamp === null || ties === null ? null : `${stamp}${ties}`;
}

// The relations a flow's condition reads, by the collection of their rows.
const relationReads = new WeakMap<object, Map<string, SExpr & { k: "related" }>>();

function relationRows(prog: Program, flow: Item & { k: "flow" }): Map<string, SExpr & { k: "related" }> {
  let found = relationReads.get(flow);
  if (!found) {
    found = new Map();
    for (const condition of [rowCondition(prog, flow), rowCondition(prog, flow, true)]) {
      if (condition) walkExpr(condition, (e) => {
        if (e.k === "related" && e.rows?.k === "name") found!.set(e.rows.n, e);
      });
    }
    relationReads.set(flow, found);
  }
  return found;
}

// What the rows of each relation the condition reads that tie the window's person are at: a window found among them
// is right while no row that ties that person comes, goes, or is written. Null when one is read for someone the row
// names, which every row of the relation may change.
function relationStamps(prog: Program, flow: Item & { k: "flow" }, env: Env): string | null {
  let out = "";
  const fields = rowFields(prog, flow);
  for (const [name, e] of relationRows(prog, flow)) {
    if (freeNames(e.who).some((one) => one !== "caller" && !flow.params.some((param) => param.name === one) && (!fields || fields.has(one)))) return null;
    const rows = env.get(name);
    let print: string | null;
    try {
      print = fingerprint(reveal(evalExpr(e.who, env)));
    } catch {
      return null;
    }
    if (rows?.t !== "list" || print === null) return null;
    rowsWith(rows.xs, "person", print);
    const stamp = rowsStamp(rows.xs, "person", print);
    if (stamp === null) return null;
    out += `\0${name}:${stamp}`;
  }
  return out;
}

// How a `where` that holds `field == something` finds its rows without reading the others. `probe` is
// what the field must equal and depends on the caller, the parameters and the shared state, never on the
// row, so it has one value for a window. The rows found are still tested against the whole `where`.
type Plan = { field: string; probe: SExpr };

const plans = [new WeakMap<object, Plan | null>(), new WeakMap<object, Plan | null>()];

// A name stands for the row's field when the row has it, except `caller` and the parameters, which the
// row never shadows. So `field` is a name that is one of the record's fields and not one of those, and
// `probe` mentions no such name either.
function planFor(prog: Program, flow: Item & { k: "flow" }, outside: boolean): Plan | null {
  const kept = plans[outside ? 1 : 0]!;
  if (kept.has(flow)) return kept.get(flow)!;
  const found = makePlan(prog, flow, outside);
  kept.set(flow, found);
  return found;
}

function makePlan(prog: Program, flow: Item & { k: "flow" }, outside: boolean): Plan | null {
  const fields = rowFields(prog, flow);
  const condition = rowCondition(prog, flow, outside);
  if (!condition || !fields) return null;
  const free = (name: string) => name !== "caller" && !flow.params.some((p) => p.name === name);
  const ofRow = (name: string) => free(name) && fields.has(name);
  const parts = conjuncts(condition);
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

// The rows the window may hold, in the order of the list, or null when every row must be read.
function candidates(prog: Program, flow: Item & { k: "flow" }, rows: readonly Value[], env: Env): Value[] | null {
  if (rows.length < INDEXED) return null;
  const plan = planFor(prog, flow, outsideOf(prog, env));
  if (!plan) return null;
  let print: string | null;
  try {
    print = fingerprint(evalExpr(plan.probe, env));
  } catch {
    return null;
  }
  return print === null ? null : rowsWith(rows, plan.field, print);
}

// `offset` is the first row a window scrolled to, or null for one that did not: it shows the first rows, or the last
// for a flow `from end`, and goes on showing the last as rows come.
function computeWindow(prog: Program, cache: FlowCache, flow: Item & { k: "flow" }, env: Env, offset: number | null, cap: number): Value {
  let xs = rowsOf(prog, flow, env);
  if (flow.sort) {
    const key = flow.sort;
    const sign = flow.desc ? -1 : 1;
    const tags = sortTags(prog, flow);
    // The sort is stable: rows of the same value keep the collection's order, which way it goes.
    xs.sort((a, b) => sign * compareForSort(field(a, key), field(b, key), tags));
  }
  const take = Math.min(flow.limit, cap);
  const last = Math.max(0, xs.length - take);
  const start = offset === null ? (flow.fromEnd ? last : 0) : Math.min(Math.max(0, offset), last);
  cache.applied.set(flow.name, start);
  xs = xs.slice(start, start + take).map((row) => project(prog, flow, row, env));
  return { t: "list", xs };
}

// A total of a flow for a window: its expression over every row of the flow the window may see, each as the view
// shows it. Kept, as a window is, until the log moves.
// `none` is a total over no rows, a guest's of a flow it is sent none of.
export function cachedTotal(prog: Program, cache: FlowCache, logSeq: bigint, total: Total, env: Env, none = false): Value {
  const flow = prog.flows.get(total.flow)!;
  env = new Map([...env, ...cache.identities]);
  const key = cache.on && !none ? totalKey(prog, cache, total, flow, env) : null;
  if (key) {
    if (cache.seq !== logSeq) {
      cache.windows.clear();
      cache.seq = logSeq;
    }
    const hit = cache.windows.get(key);
    if (hit) return hit.value;
  }
  // The checker held the total to fields the view shows, so a row is read as it is, unless the view reads a field
  // from a replica, which only the view's row holds. The total is worked out in a scope of the names it reads only,
  // since each row it walks copies the scope.
  const view = prog.views.get(flow.view);
  const found = none ? [] : rowsOf(prog, flow, env);
  const rows = view?.lookups.length ? found.map((row) => project(prog, flow, row, env)) : found;
  const scope: Env = new Map();
  for (const name of freeNames(total.expr)) {
    const value = env.get(name);
    if (value) scope.set(name, value);
  }
  const value = evalExpr(total.expr, scope.set(flow.name, { t: "list", xs: rows }));
  if (key) cache.windows.set(key, { value, start: 0 });
  return value;
}

function totalKey(prog: Program, cache: FlowCache, total: Total, flow: Item & { k: "flow" }, env: Env): string | null {
  const rows = windowKey(prog, cache, flow, env, null);
  if (rows === null) return null;
  const parts = [total.name, rows];
  for (const name of new Set(freeNames(total.expr))) {
    if (name === flow.name) continue;
    const printed = fingerprint(env.get(name));
    if (printed === null) return null;
    parts.push(name, printed);
  }
  return parts.join("\0");
}

// The totals a screen shows, each a name its windows receive.
const screenTotals = new WeakMap<object, Total[]>();

export function totalsOf(prog: Program, screen: Item & { k: "screen" }): Total[] {
  let found = screenTotals.get(screen);
  if (!found) {
    found = [...prog.totals.values()].filter((total) => total.screen === screen.name);
    screenTotals.set(screen, found);
  }
  return found;
}

// The rows of the flow that the window may see, in the collection's order.
function rowsOf(prog: Program, flow: Item & { k: "flow" }, env: Env): Value[] {
  const coll = env.get(flow.collection);
  const rows = coll?.t === "list" ? coll.xs : [];
  const where = rowCondition(prog, flow, outsideOf(prog, env));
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
  const found = candidates(prog, flow, rows, env);
  return (found ?? rows).filter(passes);
}

// A row reaches a window as its view: the fields that the view lists, and no other, and those it reads from a row of
// a replica, as an Option, since the copy may have no such row.
function project(prog: Program, flow: Item & { k: "flow" }, row: Value, env: Env): Value {
  const view = prog.views.get(flow.view);
  if (!view || row.t !== "rec") return rec({});
  const allowed = new Set(view.fields);
  // A personal field keeps its mark here, and the surface seals it for every window but its subject's.
  const shown = row.f.filter(([key]) => allowed.has(key));
  for (const lookup of view.lookups) {
    // A copy of an organisation's rows gives the row of the same organisation only (runtime/tenant.ts).
    const same = (found: Value) => !prog.tenant || sameOrganisation(prog.tenant, flow.collection, row, lookup.replica, found);
    shown.push([lookup.name, copied(env.get(lookup.replica), field(row, lookup.key), lookup.field, same)]);
  }
  // A field that reaches only its owner is marked as the owner's, as a personal value is, and the surface seals it
  // for every other window, which reads it as none. One shown to the people a relation ties to a row of the record
  // is marked with them too, `readers`, and a person's value keeps its subject.
  for (const owned of view.owned) {
    const at = shown.findIndex(([key]) => key === owned.name);
    if (at < 0) continue;
    const value = shown[at]![1];
    if (owned.relation) {
      const readers = tiedTo(prog, owned.relation, field(row, owned.to), env);
      shown[at] = [owned.name, value.t === "personal" ? { ...value, readers } : value.t === "sealed" || value.t === "forgotten" ? value : { t: "personal", subject: NONE, v: optionOf(value), readers }];
      continue;
    }
    const subject = reveal(field(row, owned.to));
    if (!subject) continue;
    // A person's value keeps its subject, and the person the field names reads it too.
    shown[at] = [owned.name, value.t === "personal" ? { ...value, readers: [subject] } : value.t === "sealed" || value.t === "forgotten" ? value : { t: "personal", subject, v: optionOf(value) }];
  }
  return rec(Object.fromEntries(shown));
}

function optionOf(value: Value): Value {
  return value.t === "some" || value.t === "none" ? value : { t: "some", v: value };
}

// The people a relation ties to the row an Id names, from an index of the field that names it.
function tiedTo(prog: Program, name: string, id: Value | undefined, env: Env): Value[] {
  const relation = prog.relations.get(name);
  const rows = relation ? env.get(relation.collection) : undefined;
  const row = reveal(id);
  const print = fingerprint(row);
  if (!relation || rows?.t !== "list" || !row || print === null) return [];
  const out: Value[] = [];
  for (const tie of rowsWith(rows.xs, relation.by, print)) {
    const by = reveal(field(tie, relation.by));
    const person = reveal(field(tie, "person"));
    if (by && person && equal(by, row)) out.push(person);
  }
  return out;
}

function copied(replica: Value | undefined, key: Value | undefined, name: string, same: (found: Value) => boolean): Value {
  if (replica?.t !== "list" || !key) return NONE;
  const found = replica.xs[rowAt(replica.xs, key, true)];
  const value = found?.t === "rec" && same(found) ? field(found, name) : undefined;
  if (!value) return NONE;
  return value.t === "some" || value.t === "none" ? value : { t: "some", v: value };
}

// What a flow's rows are made from: its collection, each replica its view reads a row of, what else of the shared
// state its condition reads, the rows of a relation its view's allow reads, and those of a relation it shows a field to. A change to any of them is a change
// to what its windows hold.
const sources = new WeakMap<object, string[]>();

function flowSources(prog: Program, flow: Item & { k: "flow" }): string[] {
  let found = sources.get(flow);
  if (!found) {
    const view = prog.views.get(flow.view);
    const fields = rowFields(prog, flow);
    const conditions = [rowCondition(prog, flow), rowCondition(prog, flow, true)].filter((one): one is SExpr => one !== null);
    const read = conditions.flatMap((one) => freeNames(one)).filter((name) => prog.shared.has(name) && !fields?.has(name));
    const shownTo = (view?.owned ?? []).flatMap((owned) => (owned.relation ? [prog.relations.get(owned.relation)?.collection ?? ""] : []));
    found = [...new Set([flow.collection, ...(view?.lookups.map((lookup) => lookup.replica) ?? []), ...read, ...shownTo])];
    sources.set(flow, found);
  }
  return found;
}

// Whether what changed reaches the rows of the flow.
export function flowChanged(prog: Program, flow: Item & { k: "flow" }, changed: Record<string, Value>): boolean {
  return flowSources(prog, flow).some((name) => changed[name] !== undefined);
}

// The tags of the kind of the field a flow sorts by, in the order the kind declares them, when it is an enum, or one
// in an Option.
function sortTags(prog: Program, flow: Item & { k: "flow" }): readonly string[] {
  const view = prog.views.get(flow.view);
  const record = view ? prog.records.get(view.of) : undefined;
  let type = record?.fields.find((item) => item.name === flow.sort)?.type;
  if (type?.name === "Option" && type.arg) type = type.arg;
  return (type && prog.enums.get(type.name)?.tags) ?? [];
}
